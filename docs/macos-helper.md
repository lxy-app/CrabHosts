# macOS 系统写入 Helper

CrabHosts 在 macOS 13+ 使用长期注册的 launchd root Helper 修改系统 hosts。Helper 在安装、更新或修复时由用户显式授权；日常桌面端和 AI Harness 写入不重复输入管理员密码。

## 架构与调用边界

```text
Slint 桌面端 ─┐
              ├─→ crabhosts-system-client（Rust 库）─→ XPC ─→ root Helper
crab CLI ─┘                                                  └─→ crabhosts-core
```

桌面端不启动 CLI 子进程。AI Harness 调用 CLI，CLI 与桌面端直接依赖同一个 Rust 客户端库。Helper 不连接网络，不接受 shell 命令、目标路径、Profile 数据库路径或授权凭据。

签名标识：

- 桌面端：`dev.crabhosts.desktop`
- CLI：`dev.crabhosts.cli`
- Helper / Mach 服务：`dev.crabhosts.hosts-helper`

XPC 双向设置 peer code-signing requirement。Helper 还对每条请求调用 `SecCodeCreateWithXPCMessage`，使用消息关联的 audit token 验证发送者；不使用 PID 或私有 API 判断身份。允许的客户端必须属于打包时指定的 Apple Team ID，并使用上述精确标识。

## 写入时序

1. 用户态生成 `SystemPlan` 和 diff。
2. 桌面端要求显式确认；AI Harness 正式写入必须同时传 `--yes` 与当前 dry-run 的 `--expected-plan`。
3. 用户态再次核对当前内容并创建备份。备份失败则不联系 Helper。
4. Helper 读取固定的 `/etc/hosts`，忽略调用方的 `CRABHOSTS_HOME` 和 `CRABHOSTS_HOSTS_FILE`。
5. Helper 重算绑定有序 `profile_ids` 的计划哈希；`apply_profiles` 还会验证只有 managed block 发生变化，并核对区块内每个 Profile 名称/ID 分节与计划身份及顺序完全一致。空组合只能删除托管区块；restore 则明确恢复完整快照。
6. 生产写入要求目标已存在且为普通文件，以 `O_NOFOLLOW` 打开核验，在同目录写临时文件，保留属主和权限，原子替换并复读验证。
7. 用户态把先前创建的 backup ID 附加到 `ApplyReport`。

XPC 请求有版本、字段和大小限制。多 Profile 组合使用协议 2；旧协议 1 Helper 必须更新，不能继续接收新的组合计划。Helper 在串行队列处理写入。连接中断或超时时结果可能不确定，调用方必须重新读取状态，不能盲目重试。

## 打包

```bash
export CRABHOSTS_CODESIGN_IDENTITY="Developer ID Application: … (TEAMID)"
export CRABHOSTS_TEAM_ID="TEAMID"
./scripts/package-macos.sh
```

产物为 `dist/CrabHosts.app`，其中包含：

```text
Contents/MacOS/CrabHosts
Contents/SharedSupport/crab
Contents/Library/LaunchServices/dev.crabhosts.hosts-helper
Contents/Library/LaunchDaemons/dev.crabhosts.hosts-helper.plist
```

脚本逐个签名嵌套可执行文件和外层 app，并执行 `codesign --verify` 与 `plutil -lint`。不使用 `codesign --deep`，不接受无法通过 Helper 身份校验的 ad-hoc 签名。正式发布需要 Developer ID Application、hardened runtime、secure timestamp 和 Apple 公证；Apple Development 签名仅用于本机开发验收。

生成可分发的公证 DMG：

```bash
export CRABHOSTS_CODESIGN_IDENTITY="Developer ID Application: … (TEAMID)"
export CRABHOSTS_TEAM_ID="TEAMID"
xcrun notarytool store-credentials CrabHosts --team-id "$CRABHOSTS_TEAM_ID"  # 首次
./scripts/package-dmg.sh
```

该脚本复用 `package-macos.sh` 构建并签名 `.app`，先公证 `.app` 并 `stapler` 附加票据，再用含 `/Applications` 快捷方式的暂存目录生成 UDZO DMG，签名后再次提交公证并附加票据。最后用 `spctl`、`codesign --verify`、`stapler validate` 复验 DMG 和其中的 `.app`，并输出 SHA-256。公证凭证默认读取 `CrabHosts`，可用 `CRABHOSTS_NOTARY_PROFILE` 覆盖；未配置凭证或任一校验失败时脚本以非零状态退出。DMG 使用 Developer ID Application 签名即可；`.pkg` 则还需要同一 Team ID 的 Developer ID Installer 证书。

## 安装、批准与更新

- 打开应用不会自动注册 Helper。
- 用户在侧栏显式选择安装、更新或修复后才调用 `SMAppService`。
- `register()` 成功不代表 launchd 立即可用；若状态为 `requiresApproval`，需要在“系统设置 → 通用 → 登录项与扩展”中允许。
- Helper 更新要求重新注册。已有 `Enabled` 旧版本时，必须使用 `unregisterWithCompletionHandler` 等待旧服务注销完成后再注册；同步注销后立即重注册可能因 ServiceManagement 时序竞争导致首次更新出现 `Operation not permitted`。实测 completion 触发时 launchd 虽已移除旧服务，Background Task Management 仍短暂记录旧条目为 enabled，此时立刻注册同样会失败；因此初始状态为 `Enabled` 且注册返回 `SMAppServiceErrorDomain` code 1 时，在同一次显式安装/更新内做有界退避重试（250ms、500ms、1s、2s×3，共约 7.75s），`RequiresApproval` 不重试。不得用无界 sleep/循环，也不得在每次重新检查时注销/注册。
- 注册后 XPC 尚未就绪时，桌面端在工作线程做有界重查并显示“已注册，等待服务就绪”；此状态和 `requiresApproval` 的“重新检查”不会再次注销/注册。不要在 `requiresApproval` 状态循环注销/注册。
- 已注册 Helper 若明确返回 `helper_protocol`（例如旧协议 1 收到协议 2 请求），说明服务已可通信但版本不兼容；桌面端必须显示“安装/更新”入口，不能误判为 XPC 等待状态而让“重新检查”形成死循环。
- 生命周期操作只存在于签名桌面应用包中；独立 CLI 只负责状态检查和日常写入。

CLI 只读预检：

```bash
crab --json helper status
```

该命令不会安装 Helper 或修改 hosts。Helper 不可用、版本不匹配或签名验证失败时，正式写入失败且不直接回退写 `/etc/hosts`。

## AI Harness

正式命令为：

```bash
crab --json profile activate <profile>  # 对每个目标执行；只改本机启用集合
crab --json system apply --dry-run
crab --json system apply --yes --expected-plan <plan-id>
crab --json system restore <backup-id> --yes --expected-plan <plan-id>
```

AI 不直接连接 XPC，不调用安装接口，不添加 `sudo`，也不把 profile 编辑或同步转换为系统应用。

安装 Helper 后，本机活动用户上下文中能执行签名 CLI 的进程可以请求系统写入而不再输入密码。`--yes` 与 `plan_id` 是工作流保护，不是本机恶意进程之间的人类同意证明；这是该权限模式的明确边界。

## 测试边界

同时设置 `CRABHOSTS_HOME` 与 `CRABHOSTS_HOSTS_FILE` 时，用户态客户端只使用临时 fixture 的直接后端，绝不把该计划发送给生产 Helper。root Helper 自身始终忽略这些变量。

核心、CLI 和无头 UI 自动化只使用临时路径。签名、SMAppService 批准、System Settings 撤销、更新、重启持久性、桌面/CLI/AI Harness 端到端以及 Apple 公证需在对应 macOS 环境中单独验收，不能由单元测试替代。

## 2026-11-08 本机验收记录

已在 macOS 26.6.2 arm64 上使用 Apple Development 签名完成以下真实验证：

- `SMAppService` 注册和 Helper 启动；桌面端显示 Helper v0.1.0、协议 1 已就绪。
- 签名 CLI 的 `helper status` 成功，精确标识和 Team ID requirement 校验通过。
- ad-hoc 签名客户端被 Helper 拒绝，未获得系统写入能力。
- AI Harness 使用的 CLI 路径完成真实 apply，备份 ID 为 `20261108T132957Z-a8493b3e`。
- CLI 完成真实 restore，写入前备份为 `20261108T143846Z-f665f2de`。
- 桌面端完成真实 apply，写入前备份为 `20261108T152216Z-dd2ce08c`；随后 dry-run 返回 `changed: false`，当前哈希与目标哈希一致。
- 首次 apply 曾出现“写入成功但响应为冲突”的结果确认异常；共享客户端已增加精确内容核对，并以模拟丢失响应测试确保不会重复写入。

2026-11-10，包含当前桌面端实装的 arm64 包已使用 Developer ID Application、hardened runtime 和 secure timestamp 完成签名，Apple 公证返回 `Accepted`，并已附加公证票据。Gatekeeper 返回 `accepted` / `Notarized Developer ID`；最终 ZIP 解压后再次通过签名、票据和 Gatekeeper 复验。该结果只覆盖当时的 arm64 分发快照；后续代码变更必须重新打包和公证，也不替代以下平台与生命周期验收。

2026-11-11，使用 `scripts/package-dmg.sh` 生成 `CrabHosts-0.1.0-macos-arm64.dmg`。`.app` 与 DMG 分别通过 Apple 公证（`Accepted`）并附加票据；DMG 内外两层 `spctl` 均返回 `accepted` / `Notarized Developer ID`，`stapler validate` 通过，DMG 内 CLI 输出 `crabhosts 0.1.0`。该 DMG 同样只覆盖当时的 arm64 分发快照。

2026-11-14，版本提升为 `0.1.1`（`CFBundleVersion` 2），生成 `CrabHosts-0.1.1-macos-arm64.dmg`。`.app` 公证提交 `771de595-2389-4d80-9e07-eadd195e5f50`、DMG 公证提交 `63b09d7a-6c18-4736-b024-624d7479b6d9` 均为 `Accepted`；DMG 与内部 `.app` 通过 Gatekeeper（`accepted` / `Notarized Developer ID`）和 `stapler validate`，内部 CLI 输出 `crabhosts 0.1.1`。DMG SHA-256 为 `b50dc03d7d78a372e5a32ee67e6fa00f95bfd71461e7659c34c11a9477389227`。该快照仍只覆盖 arm64，macOS 13 实机、撤销、重启与 Helper 更新验收边界不变。

2026-11-20，版本提升为 `0.1.2`（`CFBundleVersion` 3），生成 `CrabHosts-0.1.2-macos-arm64.dmg`（9.5 MB）。`.app` 公证提交 `88ffe3e6-4b32-40e1-a516-dc09dc891f6c`、DMG 公证提交 `3444910a-473f-469e-8929-6ad448412348` 均为 `Accepted`；DMG 与内部 `.app` 通过 Gatekeeper（`accepted` / `Notarized Developer ID`）和 `stapler validate`，内部 CLI 输出 `crab 0.1.2`。主程序、CLI、Helper 均为 arm64、hardened runtime 和安全时间戳。DMG SHA-256 为 `bda1e356422562785bd4dae5128e57574fbaadd879b3e5ab6e5639b607507a44`。发布前格式、严格 Clippy、全 workspace 测试及 23 项桌面 UI 回归通过；未安装或更新 Helper，未修改系统 hosts。

2026-12-19，版本提升为 `0.2.0`（`CFBundleVersion` 5），生成 `CrabHosts-0.2.0-macos-arm64.dmg`（9.6 MB）；按用户要求，桌面入口由旧 Slint 壳临时切换为 GPUI 壳（`crabhosts-desktop-gpui`，Rust 1.100.1 + Metal Toolchain）。`.app` 公证提交 `4d441923-3ade-438d-bb17-808b860a7af9`、DMG 公证提交 `494724a2-01be-4330-8245-b2014c9cbc69` 均为 `Accepted`；DMG 与内部 `.app` 通过 Gatekeeper（`accepted` / `Notarized Developer ID`）和 `stapler validate`，内部 CLI 输出 `crab 0.2.0`。主程序、CLI、Helper 均为 arm64、hardened runtime 和安全时间戳。DMG SHA-256 为 `6c4d3b3a0c6e047169cbd504cb12e3c46a777af4ae75c4f41c1fdd3c3dcf15ed`。发布前格式、严格 Clippy（含 GPUI）、82 项非 GPUI workspace 测试、14 项 Slint 桌面 UI 回归及 6 项 GPUI 测试通过。GPUI 壳尚未接入 Helper 安装、Profile 删除、记录编辑、系统 hosts 导入及完整设置，阶段 5 的切换验收未完成。未安装或更新 Helper，未修改系统 hosts。

2026-12-19 后续源码改动：GPUI 壳补上 Helper 状态与安装/更新入口（状态分类在 `crates/desktop-app/src/helper.rs`，侧栏展示状态并提供安装/更新、重新检查），未就绪时拒绝应用；见 `docs/gpui-migration-plan.md`。该改动没有重新生成、签名或公证 0.2.0 安装包，也没有做真实 Helper 安装/更新授权验收；现有 0.2.0 DMG 仍是上述早先快照。

2026-12-19，版本提升为 `0.2.1`（`CFBundleVersion` 6），重新生成并公证 GPUI 安装包：包含 Helper 状态/安装/更新入口（未就绪时拒绝应用）、Profile 删除、记录编辑、系统 hosts 导入、批量删除、完整设置、全屏只读查看器和动态 Tray 菜单。`.app` 公证提交 `054cb24d-5e51-47fd-95ad-4d6c16e3a326`、DMG 公证提交 `c6706116-737d-487e-948b-373ccfb54be0` 均为 `Accepted`；DMG 与 `.app` 通过 `stapler validate`、Gatekeeper 检查，内部 CLI 版本为 `0.2.1`。DMG SHA-256 为 `d43b2cdd9cecb07629767f13ffec02327c8b9acb3d5174ba9874fd2bdad1c5e0`；构建通过 `cargo test --workspace`（含 34 项 desktop-app、24 项 GPUI 测试）、严格 Clippy（workspace）与 `cargo fmt --all -- --check`。未安装或更新 Helper，未修改系统 hosts；真实 macOS 的 Tray 动态菜单、全屏查看器交互、输入法与签名包 Helper 授权验收仍未进行。

2026-12-19，实机复查 0.2.1 首次点击“安装/更新”报 `Operation not permitted`、再次点击才成功。统一日志显示 15:34:34.596 launchd 已移除旧 Helper，15:34:34.618 Background Task Management 仍以 `disposition=[enabled, allowed, notified]` 找到旧条目，随后 `registerAndReturnError` 返回 `SMAppServiceErrorDomain` code 1；15:35:01.217 同一路径（用户再次点击）时 disposition 已变为 disabled，注册提交成功，15:35:01.243 XPC 连接就绪并启动新 Helper。根因是 `unregisterWithCompletionHandler` 的 completion 早于 BTM 状态落定，不是签名或 XPC 校验失败。已在 `crates/system-client/native/macos.m` 对“原本为 Enabled 且注销后第一次注册遇到该瞬态错误”做同一次点击内的有界退避重试。

2026-12-19，版本提升为 `0.2.2`（`CFBundleVersion` 7），重新打包并公证 GPUI 安装包，包含上述 Helper 首次更新重试修复。`.app` 公证提交 `3e53e298-229b-47e5-92dd-57859190bffb`、DMG 公证提交 `ef6e80d8-f155-40ca-98ce-34cd368cde73` 均为 `Accepted`；DMG 与内部 `.app` 通过 `stapler validate`、Gatekeeper 检查，内部 CLI 输出 `crab 0.2.2`，DMG SHA-256 为 `e5b59b751afacef92744c1d63dcbc054cd4876a704347dfeb23e2c6e37e96598`。打包过程中 Apple 时间戳服务短暂返回 `The timestamp service is not available.`，失败日志保留在 `dist/CrabHosts-0.2.2-gpui-dmg-attempt1.log` 与 `attempt2.log`，第 3 次完整尝试成功；最终日志为 `dist/CrabHosts-0.2.2-gpui-dmg.log`。未自动安装或更新本机 Helper，修复的签名包首次更新验收仍需实机完成。

2026-12-20，版本提升为 `0.2.3`（`CFBundleVersion` 8），重新打包并公证 GPUI 安装包，加入 GPUI 全局 hosts 搜索（⌘K / Ctrl K 跨 Profile 定位记录，搜索只读）。`.app` 公证提交 `4c1626be-3d62-4124-81f3-b4cef189e5ba`、DMG 公证提交 `72b5505e-aed0-48c4-8bae-512c0e19c22f` 均为 `Accepted`；DMG 与内部 `.app` 通过 `stapler validate`、Gatekeeper 检查和严格签名验证，内部 CLI 输出 `crab 0.2.3`，DMG SHA-256 为 `a9beb7f97c59e5abf506e715f82655d8940de6a7d15b3e7b2fd5fb4e5c87be14`。打包前 `cargo +1.100.1 fmt --all -- --check`、严格 Clippy（workspace）与 `cargo test --workspace`（134 项）通过；未安装或更新本机 Helper，未修改系统 hosts，真实 macOS 搜索交互与签名包 Helper 验收仍需实机完成。

尚未覆盖：macOS 13 实机/VM、System Settings 撤销、重启持久性、Helper 更新和 x86_64/universal 包。2026-11-08 的开发签名包不作为正式发布验收。

2026-11-20，协议 2 多 Profile 组合、身份分节防篡改、空组合删除及完整快照 restore 已通过核心 fixture 和共享客户端测试；直接后端同时复用带最终内容/文件身份复核的 writer。本轮未安装或更新真实 Helper，未写真实 `/etc/hosts`，上述历史签名与公证结果不覆盖协议 2 变更。协议 2 的签名包、Helper 更新和桌面/CLI 真实端到端仍待单独验收。

参考：[SMAppService](https://developer.apple.com/documentation/servicemanagement/smappservice)、[SecCodeCreateWithXPCMessage](https://developer.apple.com/documentation/security/seccodecreatewithxpcmessage(_:_:_:))、Apple [TN3127](https://developer.apple.com/documentation/technotes/tn3127-inside-code-signing-requirements)。
