# 杀开关（Kill Switch）方案

## 目标

- **TUN 开着时**：本机所有联网都经过 mihomo。
- **TUN 没开、MihoBar 或内核挂了时**：本机不能连外网，流量不会绕过代理直接出去。
- **Tailscale 不经过 mihomo**，这是有意的：它照常工作，不受杀开关影响。
- **默认关闭，不影响一般用户**：这是少数用户的需求。关着时 MihoBar 不碰 pf、不调用 helper 的新操作、不安装任何开机启动项，也不因为它弹出管理员授权。
- **托盘面板不加功能**：设置页只多一行。

## 原理

macOS 自带防火墙 `pf`。规则只过滤**物理网卡往外的连接**：

| 放行 | 依据 |
| --- | --- |
| root 的 TCP/UDP 连接 | 内核是 setuid root 程序，pf 按有效用户判断（`man pf.conf` 的 `user`），所以 mihomo 连节点、解析节点域名都属于 root。Tailscale 的网络扩展也以 root 运行 |
| 局域网（按目的地址） | 私有网段、链路本地地址、组播、广播：路由器和它的 DNS、打印机、AirPlay、Bonjour |
| DHCP / DHCPv6 | 获取地址（源端口 68/546 是特权端口，实际只有系统能用） |
| 其余 | **拦截**，包括 ICMP |

不过滤的接口：`lo0`（系统代理端口）、`utun*`（mihomo 的 TUN、Tailscale）、`awdl0` / `llw0`（AirDrop）。

结果：

| 状态 | 普通程序 |
| --- | --- |
| TUN 开着、内核运行 | 走 TUN 交给 mihomo，正常；直连规则（DIRECT）由 mihomo 代连，也正常 |
| 只开系统代理 | 走代理的程序正常；不走代理的程序（终端工具等）被拦截 |
| 内核停了或挂了 | 外网全部被拦截，局域网可用 |

### 已知的漏洞

1. **所有 root 进程都能直连**：系统服务（`apsd`、系统更新、证书检查）、以 `sudo` 运行的命令、第三方 root helper。pf 只能按用户匹配，无法按程序匹配，而 mihomo 又必须是 root 才能创建 TUN。
2. **其他隧道接口不过滤**：Tailscale 出口节点、公司 VPN 会让流量绕过 mihomo。**不要和出口节点同时使用。**
3. **局域网放行**：路由器自带的代理（本机路由器 `192.168.99.1` 也在做 fake-ip）可以被当作出口使用。
4. **不在列表里的网卡**（手工版写死了网卡列表）：新的 USB 网卡、iPhone 网络共享、桥接模式的虚拟机。

MihoBar 不提供更严格的模式（只放行节点 IP）。需要的用户可以在手工版里自行改规则。

## 关键设计决定

1. **规则挂在 `com.apple/250.MihoBarKillSwitch` 子规则组下，不改 `/etc/pf.conf`。**系统主规则集里的 `anchor "com.apple/*"` 会执行它。不替换主规则集，也就不影响系统和其他软件的规则。
2. **用令牌启用 pf**：`pfctl -E` 返回令牌，关闭时用 `pfctl -X 令牌` 归还。pf 的启用是引用计数的，不用 `pfctl -d`，以免把其他软件依赖的 pf 一起关掉。
3. **重启后自动恢复**：规则存在内核内存里，每次开机都会清空。macOS 开机时会由 `com.apple.pfctl` 加载 `/etc/pf.conf`，但**不启用 pf**。所以开机后只需要加载子规则组并 `pfctl -E`。负责这件事的开机启动项**只在用户开启杀开关时安装**，关闭时移除，不给其他用户增加开机运行的进程。
4. **规则文件和状态文件必须是 root 所有**（`/Library/Application Support/MihoBar/`，`root:wheel` 644）。如果开机由 root 加载一个用户可写的文件，任何以用户身份运行的程序都能改掉杀开关。
5. **由 helper 生成规则，不接受任意规则文本**：App 只传结构化参数（是否放行局域网、局域网网段）。即使有进程冒充 App 调用 helper，也写不进任意规则。现在 App 是 ad hoc 签名，helper 对调用方的校验偏弱，这一点是前提。
6. **网卡不写死**：helper 用 SystemConfiguration 枚举物理网卡，网卡变化时（插拔网卡、开启网络共享）重新生成规则。
7. **不强制所有用户升级 helper**：新操作需要新版 helper，但**不提高全局要求的 helper 版本**，否则所有用户更新 App 后都会被要求输入管理员密码重装 helper。只在用户**打开杀开关时**检查 helper 是否支持，不支持再提示重装。

## 第 0 步：手工版（现在就能用）

文件在 `~/Library/Application Support/mihobar/killswitch/`（已写好，语法检查通过，**尚未加载**）。需要先改造两处：

1. **改用子规则组**：`on.sh` 改为 `pfctl -a com.apple/250.MihoBarKillSwitch -f 规则`，再 `pfctl -E`；`off.sh` 改为清空这个子规则组。不再替换主规则集。
2. **开机自动加载**：
   - `install.sh`（`sudo` 执行）：把规则复制到 `/Library/Application Support/MihoBar/killswitch.conf`（`root:wheel` 644），安装 `/Library/LaunchDaemons/dev.mihobar.killswitch.plist`（`RunAtLoad`：加载子规则组，然后 `pfctl -E`）。
   - `uninstall.sh`：移除启动项、清空子规则组、删除规则文件。

逃生通道（不需要联网）：`sudo pfctl -a com.apple/250.MihoBarKillSwitch -F all`。

## 第 1 阶段：MihoBar 功能

**helper**（`helper/src/`，协议版本 `HELPER_VERSION` 升到 2）：
- 新增操作 `killswitch_enable(参数)`、`killswitch_disable`、`killswitch_status`，以及 `capabilities`（App 据此判断 helper 是否支持杀开关）。
- 生成规则是纯函数：输入参数，输出规则文本，写单元测试。
- 加载、撤销子规则组，管理 pf 令牌。
- 枚举物理网卡；网卡变化时重新生成规则。
- 旧版 helper 不认识新操作时，只在用户打开杀开关时提示重装 helper（见设计决定 7），不影响其他用户。

**App**：
- 设置页加一行「杀开关」，一个**三选一菜单**（和「自动更新」那一行同样的弹出菜单），**默认「关闭」**：

  | 模式 | 何时断网 | 规则何时撤销 | 重启电脑后 |
  | --- | --- | --- | --- |
  | **关闭**（默认） | 从不 | — | 不影响 |
  | **意外退出时断网** | 内核或 MihoBar 意外退出（崩溃、被强制结束） | 主动停止内核、退出 MihoBar 时，请求 helper 撤销 | 不恢复：开机后等 MihoBar 启动内核时再加载 |
  | **始终断网** | 只要内核没在运行，包括主动停止、退出、开机后内核还没启动 | 只在切回「关闭」时撤销 | 开机即恢复（第 2 阶段，只有这个模式安装开机启动项） |

  规则何时加载：「意外退出时断网」在内核启动时加载；「始终断网」在选中时立即加载，内核启动时如果规则不在（比如开机启动项还没生效）也会补上。意外退出时规则留在内核里，所以会断网。
- 同一个菜单里有一个勾选项 **「允许访问局域网」，默认勾选**，只在两种开启模式下出现。
- 第一次选择开启模式时，弹出说明：作用、对局域网和需要网页登录的 Wi‑Fi 的影响、只开系统代理时终端工具会被拦截、root 进程不受限制，以及如何解除。
- 杀开关开着、内核又没运行时：面板顶部显示一句提示，并给出「启动内核」和「暂停 5 分钟」两个按钮。「暂停」用于酒店、机场这类需要网页登录的 Wi‑Fi。菜单栏图标不新增状态。

## 第 2 阶段：开机恢复

- 用户选择「始终断网」时，helper 安装一个单独的开机启动项 `/Library/LaunchDaemons/dev.mihobar.killswitch.plist`（`RunAtLoad`），关闭时移除。**不给 helper 本身加 `RunAtLoad`**，没开杀开关的用户开机时不会多运行任何进程。
- 开机启动项读取 `/Library/Application Support/MihoBar/killswitch.json`（root 所有，只由 helper 写入），按其中的设置重新加载规则并启用 pf。
- **只有「始终断网」模式安装这个启动项**；切到「意外退出时断网」或「关闭」时移除。
- 卸载 helper 时一并清除启动项、规则和状态文件，README 的卸载命令也同步更新。

## DNS（相关但独立）

本机的系统 DNS 由 Tailscale（`100.100.100.100`）和路由器接管，不经过 mihomo，git、ssh 等会拿到路由器的 fake-ip 而连接失败。这和杀开关无关，可以单独处理：

- 在覆写里设置 `tun.dns-mode: native`，同时用 `nameserver-policy` 把 `+.ts.net` 交给 `100.100.100.100`，并把 `ts.net` 加进 fake-ip 过滤（rule 模式：`DOMAIN-SUFFIX,ts.net,real-ip`）。
- 必须先测试**内核退出后系统 DNS 能否恢复**（mihomo 文档没写），确认没问题再考虑设为默认。
- 收窄局域网放行范围之前，先解决 DNS 问题，否则换到网段不同的网络后，DNS 会被拦截。

## 测试

每个场景都要确认三件事：有没有断网、能不能恢复、有没有绕过 mihomo 的连接。

| 场景 | 预期 |
| --- | --- |
| TUN 开着，浏览网页、`git`/`ssh`、DIRECT 网站 | 正常 |
| 在面板里停止内核（意外退出时断网 / 始终断网） | 外网恢复 / 外网被拦截 |
| `kill -9` 内核、MihoBar 崩溃 | 外网被拦截，局域网正常 |
| 重启电脑（第 2 阶段） | 按设置恢复 |
| 切换 Wi‑Fi、睡眠唤醒、插拔网卡 | 规则跟随，没有漏网 |
| Tailscale 访问 tailnet 设备 | 正常，不经过 mihomo |
| 需要网页登录的 Wi‑Fi，按「暂停 5 分钟」 | 能登录，5 分钟后恢复拦截 |
| 切回「关闭」、卸载 helper | 规则全部清除，`pfctl -a com.apple/250.MihoBarKillSwitch -s rules` 为空，开机启动项已移除 |
| **从未打开杀开关的用户**（默认） | 更新后不弹管理员授权；没有开机启动项；pf 状态和更新前一致 |

单元测试：规则生成（局域网选项、网卡列表）、helper 的参数校验。

## 风险

- helper 的权限变大了，它能改防火墙。设计决定 5（只接受结构化参数）是前提；以后用 Developer ID 签名后，要把 helper 对调用方的校验固定到 Team ID。
- 规则写错可能把用户自己锁在外面：设置开关、`uninstall`、手动清空命令这三条退路都要保证可用，并写进 README。
- 需要网页登录的 Wi‑Fi、只开系统代理时的终端工具，都会被拦截。界面上要提示，并提供「暂停」。
