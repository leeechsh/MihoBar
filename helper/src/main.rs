//! MihoBar's privileged helper (after the design of ClashBar's
//! `ProxyHelper`): a launchd daemon, run as root, that sets the macOS system proxy for the
//! app over XPC, and its kill switch (`killswitch`). Only `dev.mihobar.app` may connect.

mod killswitch;
mod protocol;
mod proxy;
mod xpc;

use protocol::{key, op};

/// Answers one request (`reply` gets `ok`, `error` and the values).
fn handle(request: &xpc::Object, reply: &xpc::Object) {
    let ports = || proxy::Ports {
        http: request.int(key::HTTP_PORT),
        https: request.int(key::HTTPS_PORT),
        socks: request.int(key::SOCKS_PORT),
    };
    let host = || request.string(key::HOST).unwrap_or_default();
    let result: proxy::Result<()> = match request.string(key::OP).as_deref() {
        Some(op::PING) => Ok(()),
        Some(op::SET_PROXY) => proxy::set_system_proxy(&host(), &ports()),
        Some(op::CLEAR_PROXY) => proxy::clear_system_proxy(),
        Some(op::GET_STATE) => proxy::is_system_proxy_enabled().map(|on| reply.set_bool(key::ENABLED, on)),
        Some(op::GET_ACTIVE_TARGET) => proxy::active_target().map(|target| {
            if let Some((h, p)) = target {
                reply.set_string(key::HOST, &h);
                reply.set_int(key::PORT, p);
            }
        }),
        Some(op::IS_CONFIGURED) => {
            proxy::is_system_proxy_configured(&host(), &ports()).map(|c| reply.set_bool(key::CONFIGURED, c))
        }
        Some(op::GET_EXCEPTIONS) => proxy::exceptions().map(|list| reply.set_string(key::EXCEPTIONS, &list.join("\n"))),
        Some(op::SET_EXCEPTIONS) => {
            let raw = request.string(key::EXCEPTIONS).unwrap_or_default();
            let list: Vec<String> = raw.lines().map(str::to_owned).collect();
            proxy::set_exceptions(&list)
        }
        Some(op::CAPABILITIES) => {
            reply.set_string(key::CAPABILITIES, protocol::capability::KILLSWITCH);
            Ok(())
        }
        Some(op::KILLSWITCH_ENABLE) => {
            let settings = killswitch::Settings { allow_lan: request.bool(key::ALLOW_LAN), persist: request.bool(key::PERSIST) };
            killswitch::enable(settings).map(|ifs| reply.set_string(key::INTERFACES, &ifs.join(" ")))
        }
        Some(op::KILLSWITCH_DISABLE) => killswitch::disable(),
        Some(op::KILLSWITCH_STATUS) => killswitch::status().map(|(active, rules)| {
            reply.set_bool(key::ACTIVE, active);
            reply.set_string(key::RULES, &rules);
        }),
        other => Err(format!("Unknown request: {}", other.unwrap_or("-"))),
    };
    match result {
        Ok(()) => reply.set_bool(key::OK, true),
        Err(e) => {
            reply.set_bool(key::OK, false);
            reply.set_string(key::ERROR, &e);
        }
    }
}

/// `handle`, counted busy while it runs (the idle exit waits for it).
fn handle_counted(request: &xpc::Object, reply: &xpc::Object) {
    let _busy = idle::Busy::new();
    handle(request, reply);
}

/// The helper exits after a while with nothing to do; launchd starts it
/// again on the next request (its Mach service), which the app retries
/// once should the exit catch it in flight.
mod idle {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    const AFTER: Duration = Duration::from_secs(60);

    /// Requests (and the restore) running, and when the last one ended.
    static STATE: Mutex<(usize, Option<Instant>)> = Mutex::new((0, None));

    pub struct Busy;

    impl Busy {
        pub fn new() -> Self {
            STATE.lock().unwrap_or_else(|e| e.into_inner()).0 += 1;
            Busy
        }
    }

    impl Drop for Busy {
        fn drop(&mut self) {
            let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
            state.0 -= 1;
            state.1 = Some(Instant::now());
        }
    }

    pub fn exit_when_idle() {
        STATE.lock().unwrap_or_else(|e| e.into_inner()).1 = Some(Instant::now());
        std::thread::spawn(|| {
            loop {
                std::thread::sleep(Duration::from_secs(5));
                let state = STATE.lock().unwrap_or_else(|e| e.into_inner());
                if state.0 == 0 && state.1.is_some_and(|t| t.elapsed() >= AFTER) {
                    // Exits holding the lock: no request starts meanwhile.
                    std::process::exit(0);
                }
            }
        });
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("--version") => println!("{}", protocol::HELPER_VERSION),
        Some("--print-plist") => print!("{}", protocol::launchd_plist()),
        _ => {
            // At boot (`RunAtLoad`) and on each start after an idle exit.
            std::thread::spawn(|| {
                let _busy = idle::Busy::new();
                if let Err(e) = killswitch::restore() {
                    eprintln!("mihobar kill switch: {e}");
                }
            });
            idle::exit_when_idle();
            xpc::listen_mach_service(protocol::MACH_SERVICE_NAME, protocol::ALLOWED_CLIENT_REQUIREMENT, handle_counted)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The whole protocol over a real XPC connection (an anonymous one:
    /// no launchd, no root). Reads succeed; writes fail without root.
    #[test]
    fn answers_over_xpc() {
        let (_listener, endpoint) = xpc::anonymous_listener(handle);
        let client = xpc::Client::from_endpoint(&endpoint);
        let request = |op: &str| {
            let r = xpc::Object::dictionary();
            r.set_string(key::OP, op);
            r
        };
        let ping = client.send(&request(op::PING)).unwrap();
        assert!(ping.bool(key::OK));
        let state = client.send(&request(op::GET_STATE)).unwrap();
        assert!(state.bool(key::OK));
        let exceptions = client.send(&request(op::GET_EXCEPTIONS)).unwrap();
        assert!(exceptions.bool(key::OK));
        let caps = client.send(&request(op::CAPABILITIES)).unwrap();
        assert!(caps.bool(key::OK));
        assert_eq!(caps.string(key::CAPABILITIES).as_deref(), Some(protocol::capability::KILLSWITCH));
        let unknown = client.send(&request("nope")).unwrap();
        assert!(!unknown.bool(key::OK));
        assert_eq!(unknown.string(key::ERROR).as_deref(), Some("Unknown request: nope"));
        let set = request(op::SET_PROXY);
        set.set_string(key::HOST, "127.0.0.1");
        set.set_int(key::HTTP_PORT, 7897);
        let reply = client.send(&set).unwrap();
        if unsafe { getuid() } != 0 {
            assert!(!reply.bool(key::OK));
            assert!(reply.string(key::ERROR).unwrap().contains("root"));
        }
    }

    unsafe extern "C" {
        fn getuid() -> u32;
    }
}
