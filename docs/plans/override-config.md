# 覆写配置（override.yaml）实施计划

## 目标

- 用户在**仪表盘**里维护一份 MihoBar 自己的配置 `override.yaml`，用它补充或修改订阅里的项（DNS、hosts、sniffer、规则等）。状态栏面板不新增任何东西。
- **面板进程**把「订阅文件 + override.yaml + 面板设置」合并成 `runtime/config.yaml`，检查通过后用它启动或重载内核。订阅文件始终保持原样。
- 仪表盘保存后通过**父子进程管道**（方案 A）通知面板重新合并并重载，不定时检查文件。

## 核心约束：托盘面板不加功能、不加内存

仪表盘的功能和内存不受限制，但面板进程（常驻，约 40 MB）不能变重：

- **面板不加任何界面**：覆写的全部编辑功能只在仪表盘里。
- **面板不解析 YAML**：合并在一个**用完即退出的子进程** `mihobar-runtime` 里完成。面板只负责启动它、读取它输出的一行 JSON 结果，再启动或重载内核。
  - 实测（`serde_yaml_ng`，解析加写出）：14 KB 的订阅峰值多占 0.7 MB；1.7 MB 的大订阅（3,000 个节点、30,000 条规则）峰值多占 **22 MB**，耗时 30 ms。如果在面板进程里合并，这部分内存就算在面板头上，释放后分配器也不一定全部还给系统。放到子进程里，退出后全部归还。
  - 面板本来每次启动、切换配置前就要跑一次 `mihomo -t` 子进程，现在改成跑 `mihobar-runtime`，由它负责合并加 `-t` 检查，进程数不变。
- **面板新增的只有**：启动子进程并读取结果（`apply_runtime`）；一个阻塞读取管道的线程（同时替代每 2 秒一次的仪表盘进程检查，不会增加负担）。
- **验收标准**：用 `footprint` 测面板进程，分别在空闲时和重载之后测，和改动前相比**不超过 +1 MB**。每个 PR 都要在描述里写明测量结果。

## 设计要点

### 合并顺序（后面的覆盖前面的）

```
订阅文件（原样）
  ⊕ override.yaml          仪表盘写，面板只读
  ⊕ 面板设置（core_settings，存在 settings.json）
  ⊕ 内置兜底（缺代理端口 → mixed-port: 7897；缺 DNS → 内置默认 DNS）
  ↓
runtime/config.yaml → mihomo -t 检查 → -f 启动 / PUT /configs 重载
```

### override.yaml 的语法（沿用 Mihomo Party 的写法）

| 写法 | 含义 |
| --- | --- |
| `key:` | 字典逐层深度合并；普通值和列表整体替换 |
| `+key:` | 列表插到前面（主要用于 `+rules:`） |
| `key+:` | 列表追加到后面；对 `rules` 来说，追加在订阅的 `MATCH` 规则之前 |
| `key!:` | 整块替换，不做深度合并（比如 `dns!:`） |
| `<…>` | 键名本身以 `+` 开头或结尾时，用尖括号转义，比如 `<+.google.cn>:` |

- `dns` 也是深度合并，`nameserver-policy` 这类表逐项合并（避开 Clash Verge Rev 整体替换的问题）。
- 默认文件只有说明注释，其余为空。

### 字段归属

| 字段 | 归属 | override 里写了会怎样 |
| --- | --- | --- |
| `mode`、`port`、`socks-port`、`mixed-port`、`redir-port`、`tproxy-port`、`allow-lan`、`ipv6`、`tcp-concurrent`、`log-level`、`tun.enable`、`tun.stack` | 面板 | 合并时丢弃，仪表盘标注「由面板管理，已忽略」 |
| `external-controller`、`external-controller-cors`、`secret` | 订阅文件（没写时用 `127.0.0.1:9090`） | 同上：丢弃并提示，保证面板总能连上内核 |
| 其他所有字段 | override | 正常生效 |

### 内置兜底

只在合并结果里**仍然缺少**时才补：
- 没有任何代理端口 → `mixed-port: 7897`（沿用现有的 `DEFAULT_MIXED_PORT`）。
- 没有 `dns`，或者 TUN 开着但 `dns.enable` 不是 true → 补一份内置的默认 DNS（fake-ip，国内 DoH），并在日志里记一条。

## 第一阶段完成情况（和计划的出入）

- 合并代码和命令行工具放在同一个 crate `runtime/` 里（库 `mihobar_runtime` 加二进制 `mihobar-runtime`），没有另建 `crates/overrides`。第二阶段仪表盘做预览时，主 crate 直接依赖这个库即可。
- DNS 兜底只在 **TUN 开着时**生效。不开 TUN 时，没有 `dns` 的订阅照旧用系统 DNS，避免改变现有用户的行为。
- 控制端口和 secret 仍由面板从订阅文件里读（`apply_controller_from_config`）。override 改不了它们，所以结果相同，`mihobar-runtime` 也就不用输出这两项。
- 找不到 `mihobar-runtime` 时（比如漏打包），面板退回到直接用订阅文件启动，并在日志里警告。
- 内存：打包后的 `mihobar-runtime` 617 KB。面板进程的测量要等安装新版后再做；改动前的基线是 v0.2.8 运行中 50 MB（峰值 55 MB）。

## 第一阶段：合并核心和运行配置

只改面板进程，不涉及仪表盘界面。做完后的效果：内核改为读取运行配置；手动编辑 `override.yaml` 后，在重载、重启、切换配置或订阅更新时生效。

### 1.1 代码组织和 YAML 依赖

- 新建 workspace 成员 `crates/overrides`（库，纯函数）和 `runtime/`（二进制 `mihobar-runtime`）。`mihobar-runtime` 和 `helper/` 一样单独构建，由 `scripts/package.sh` 放进 `Contents/MacOS/`，release 工作流的架构检查里也要加上它。
- YAML 库只加在 `crates/overrides` 里，首选 `serde_yaml_ng`（需要它的有序 `Mapping`、锚点解析和 `apply_merge()`）。实测 strip 后的小程序约 600 KB。
- 主 crate（面板和仪表盘共用同一个二进制）依赖 `crates/overrides`，只给**仪表盘**做预览用。面板的代码路径不调用它，所以只多占磁盘上的代码段，不多占常驻内存。实现时要确认这一点：可以把预览相关的调用放在仪表盘进程才会执行的分支里，或者干脆让仪表盘预览也调用 `mihobar-runtime --preview`。二选一，在 2.2 定。
- 加依赖前确认：维护状态、编译时间、安装包增加多少（记录在 PR 里）。

### 1.2 `crates/overrides`（纯函数，不碰 Model）

- `parse_profile(text) -> Result<Value>`：解析订阅文件，展开锚点和 `<<` 合并键。
- `parse_override(text) -> Result<Value>`：解析 override，空文件当作空字典。
- `merge(base, over) -> (Value, Vec<Ignored>)`：按上面的语法合并；遇到面板管的字段时丢弃，并记进 `Ignored`。
- `apply_panel(value, &CoreSettings, tun_allowed, tun_stack)`：写入面板设置。端口留空的用订阅里的值；`tun.enable` 只在已授权时为 true。
- `apply_fallbacks(value) -> Vec<Fallback>`：内置兜底。
- `build_runtime(profile, override, panel) -> Result<Runtime>`：把上面几步串起来，返回 YAML 文本、`Ignored` 和 `Fallback` 列表，以及控制端口和 secret。
- **单元测试**：
  - 深度合并；`+rules` / `rules+`（在 `MATCH` 之前）；`key!`；`<+.x>` 转义。
  - 锚点和 `<<` 合并键。
  - 面板字段被丢弃；端口留空时沿用订阅；TUN 未授权时 `tun.enable` 为 false。
  - DNS 兜底：订阅有 DNS 时不碰；没有时补上；开着 TUN 且 `dns.enable: false` 时补上。
  - 空 override 时，合并结果只等于「订阅 + 面板设置」。

### 1.3 路径（`src/paths.rs`）

- 新增 `override_file()` → `mihobar/override.yaml`；`runtime_dir()` → `mihobar/runtime/`；`runtime_file()` → `runtime/config.yaml`。
- `bootstrap` 创建 `runtime/`。`override.yaml` 不存在时写入只有注释的模板。
- `override.yaml` 不放在 `config/` 里，所以不会被 `scan_config_files` 当成一个配置列出来。

### 1.4 `mihobar-runtime`（子进程，用完即退出）

```
mihobar-runtime --home <数据目录> --profile <订阅文件> --core <mihomo 路径>
  stdin：一行 JSON，包含面板设置（core_settings、TUN 是否已授权、stack、覆写总开关）
  1. 读订阅文件和 override.yaml（总开关关掉时当作空）
  2. build_runtime(...)
  3. 写到 runtime/config.yaml.tmp，跑 mihomo -d <home> -f <tmp> -t
  4. 通过 → 改名为 runtime/config.yaml；失败 → 删除临时文件，旧的运行配置不动
  stdout：一行 JSON
    {"ok":true,"controller":"127.0.0.1:9090","secret":null,"ignored":[…],"fallbacks":[…]}
    或 {"ok":false,"error":"…"}
```

- 订阅更新时用 `--profile <新下载的临时文件> --check-only`：只合并和检查，不写运行配置，通过后由面板替换订阅文件（见 1.6）。
- 开发和测试时（不是打包的 App），面板从 `target/` 目录找这个二进制，测试脚本先构建它。

### 1.5 统一入口 `Model::apply_runtime(reason)`（`src/model.rs`）

```
apply_runtime(reason: Start | Restart | Switch | Reload | OverrideSaved | SubscriptionUpdated)
  1. 在后台线程启动 mihobar-runtime，从 stdin 传入面板设置，等它输出结果（复用现有的 blocking）
  2. 失败 → 报错返回，内核继续用旧配置
  3. 成功 → 更新控制端口和 secret（ApiTarget），记录 ignored 和 fallbacks
  4. 按 reason 处理：
       Start / Restart / Switch → 用 runtime 文件启动或重启
       Reload / OverrideSaved / SubscriptionUpdated → PUT /configs（解析后的真实路径），
                                                     失败时退回重启
```

- **串行执行**：加一个 `runtime_busy` 标记和一个待办标记。正在执行时又来了请求，就只记一个待办，等这次结束后再执行一次。
- 改动这些调用方：
  - `start_core_inner`、`restart_core_inner`：现在的 `config_validation_failure(profile)` 加 `core.start(profile)` 改成 `apply_runtime(Start / Restart)`。
  - `select_config`：内核在运行时，先合并并检查新配置，再切换。
  - `reload_config`：改成 `apply_runtime(Reload)`；保留刚加的 `reloading_config` 标记。
  - `apply_controller_from_config`：控制端口和 secret 改为从 `mihobar-runtime` 的结果里读。
  - `CoreProcess::validate_config`（面板直接跑 `mihomo -t`）不再由面板调用，检查都在 `mihobar-runtime` 里做。
- `last_successful_config_path` 仍然记订阅文件的路径，不记运行配置的路径。
- `complete_bootstrap` 里的 `apply_settings_overlay` 这一阶段先**保留**，作为保险：面板设置已经写进运行配置，PATCH 一次不会改变任何值。等第二阶段确认没问题后，再考虑去掉它和 `reloading_config`。

### 1.6 订阅更新先检查再替换（`src/subscriptions.rs`）

- `refresh_remote_config` 和 `import_remote_config`：下载到临时文件 → `mihobar-runtime --check-only` → 通过才写入 `config/`。
- 检查不通过：旧订阅文件保留不动，界面上标为失败（`RemotePhase::Failed`），日志里记下 `-t` 的输出。
- `import_local_config` 同样处理：被覆盖的是当前在用的配置时，先检查再替换。

### 1.7 测试

- UI 测试（`App.test.tsx`），测试数据目录里放一份 override：
  - 新增 `tests/fixtures/override.yaml`，内容只有 `+rules:` 一条，加上一项 `hosts`；`scripts/test.sh` 的 `with_profile` 把它复制进测试目录。
  - 启动内核后检查 `GET /configs`、`GET /rules`：规则列表第一条是 override 里那条。
  - 用一份 YAML 写错的 override 重载：内核继续运行，界面有错误提示，旧规则仍在。
- 再加一个没有 `dns` 的配置（`tests/fixtures/NoDns.yaml`）：启动后检查 DNS 兜底已经补上。
- 原有 17 个 UI 测试必须全部通过（尤其是 restart、reload 和端口相关的几个）。
- `mihobar-runtime` 的集成测试：给定订阅、override 和面板设置，检查输出的 JSON 和写出的运行配置；YAML 写错时输出 `ok:false`，旧的运行配置保持不动。
- **内存验收**：打包后用 `footprint <pid>` 测面板进程，分别在空闲时、重载之后、导入 1.7 MB 的大订阅之后测，和改动前相比不超过 +1 MB。

## 第二阶段：管道和仪表盘覆写页

### 2.1 父子进程管道（`src/model.rs`，新模块 `src/ipc.rs`）

- `AdvancedLaunch::command`：stdin 和 stdout 从 `null` 改成 `piped()`，stderr 仍然是 `null`。
- 消息格式：每行一个 JSON，带 `id`。
  - 仪表盘 → 面板：`{"id":1,"op":"apply-overrides"}`
  - 面板 → 仪表盘：`{"id":1,"ok":true}`，或 `{"id":1,"error":"…","ignored":[…]}`
- **面板端**：一个线程阻塞读取子进程的 stdout，每读到一行，就通过 channel 交给主线程，调用 `apply_runtime(OverrideSaved)`；结果写进子进程的 stdin。
  - 读到 EOF 说明仪表盘已经退出，这时回收进程。这样可以去掉 `reap_advanced_process` 每 2 秒一次的 `try_wait`。
- **仪表盘端**：一个线程读 stdin，把回复交给等待中的请求；写 stdout 用锁保护。
- **开发和测试时**（不是打包的 App，仪表盘和面板在同一个进程）：直接调用 `apply_runtime`，不走管道。
- 每条请求都有超时（比如 30 秒）：超时显示「面板没有回应」。

### 2.2 仪表盘「覆写」页

- 在 `ManagerSection` 里加 `Overrides`（key `"overrides"`），并加上侧边栏图标和中英文文案；新文件 `src/ui_zoverride.rs`。
- 仪表盘的内存不受限制：预览可以在仪表盘进程里直接调用 `crates/overrides`。
- **仪表盘需要读到的信息**：
  - `settings.json`（只读）：当前选中的配置、`core_settings`、覆写总开关。仪表盘不写这个文件。
  - 订阅文件和 `override.yaml`（读）。
- **标签页**：
  1. **DNS**：选「使用订阅的」/「覆盖」，可以编辑 `enhanced-mode`、`nameserver`、`fallback`、`fake-ip-filter`。只改 override 里的 `dns` 这一项，文件的其他部分（包括注释）保持原样。
     - 只改一项又要保留注释：第一阶段用的 YAML 库重新输出时会丢注释。可以把表单改动的范围限制在 `dns` 这一块的文本，做定点替换；或者接受「用表单保存时注释会丢失」，并在界面上提示。动手前先定方案。
  2. **规则**：编辑 `+rules:` 列表，一行一条，带简单的格式检查。
  3. **YAML**：直接编辑整份 `override.yaml`。
     - 先确认 NSH 的多行输入和语法高亮在 `nsh-platform-macos` 当前启用的 features 下能用（`Cargo.toml` 里关掉了 editors 等 features），并记录打开后内存增加多少。
  4. **预览**：在本地调用 `build_runtime`，显示运行配置和订阅原文的差异（`nsh-base::diff`），以及被忽略的字段和用到的兜底。
- **保存**：仪表盘本地检查（`build_runtime` 加 `-t`）→ 写入 `override.yaml`（先写临时文件再改名）→ 管道发 `apply-overrides` → 面板调用 `apply_runtime(OverrideSaved)` → 回复后显示「已应用」或错误。
- **总开关**「启用覆写」：存在 `settings.json`，由面板写。仪表盘通过管道发 `{"op":"set-override-enabled","value":false}`，面板保存并重新应用。

### 2.3 测试

- 单元测试：管道消息的编码和解码；超时；多条请求时 `id` 对得上。
- UI 测试（开发模式，同一进程）：打开覆写页，在 YAML 标签写一条 `+rules:`，保存，检查 `GET /rules` 第一条；关掉总开关后这条规则消失。
- 手动测试打包后的 App：仪表盘作为独立进程运行时保存覆写，内核随即重载；关掉仪表盘后，面板不再有 2 秒一次的检查（用 `sample` 或活动监视器确认）。

## 第三阶段（以后）

- 针对单个配置的覆写：`override/<配置名>.yaml`，放在全局 override 之上。
- 往订阅已有的策略组里插入节点。
- 外部编辑器修改 `override.yaml` 后自动生效（FSEvents，走和管道同一个 `apply_runtime` 入口）。

## 风险和待定

| 项 | 说明 |
| --- | --- |
| YAML 库 | `serde_yaml` 已停止维护，`serde_yaml_ng` 是社区接手的版本；也可以考虑 `saphyr`。在 1.1 定下来 |
| 表单编辑时保留注释 | 见 2.2，动手前定方案 |
| NSH 编辑器 features | 打开多行输入或语法高亮可能需要启用额外的 features，影响内存。在 2.2 测量 |
| 超大订阅 | 1.7 MB 实测 30 ms、峰值 22 MB，都在子进程里，退出后归还 |
| 子进程启动开销 | 每次启动、切换、重载多一次进程启动（预计几十毫秒），和原来的 `mihomo -t` 一样是一次子进程 |
| `PUT /configs` 断开连接 | 内核重载会断开当前连接，这和现在的订阅更新行为一样。仪表盘保存时提示一次 |

## 交付顺序

1. 第一阶段做成一个 PR：1.1 → 1.2（带单元测试）→ 1.3 → 1.4 → 1.5 → 1.6 → 1.7。
2. 第二阶段做成一个 PR：2.1（管道，顺带换掉 2 秒一次的进程回收检查）→ 2.2 → 2.3。
3. 每个 PR 合并前：`cargo test --lib` 和 `scripts/test.sh` 全部通过，打包后手动测试一次，在 PR 描述里写明面板进程的内存测量结果，更新 README 的功能说明。
