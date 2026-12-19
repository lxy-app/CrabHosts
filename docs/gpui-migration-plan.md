# GPUI 桌面迁移计划

- 状态：已决策，待实施
- 日期：2026-12-17
- 范围：仅替换桌面 UI 外壳；`crates/core`、`crates/system-client`、CLI 与 macOS Helper 的安全边界和稳定契约不变
- 目标：用 GPUI 重建桌面界面，保留现有操作流程与安全语义，并将绿色主题替换为中性灰 + 蓝色的常见浅色/暗黑配色

## 1. 迁移原则

1. 保留 `crates/core`、`crates/system-client`、`crates/cli`、`apps/macos-helper`。更换 UI 不改变 Profile 数据、`activation.json`、`preferences.json`、备份格式、CLI JSON、退出码或 Helper 协议。
2. UI 可以重新设计，但操作语义不变：编辑 Profile 不写系统 hosts，启用状态只改变本机激活集合，系统写入必须经过预览和明确确认，`--expected-plan`/`plan_id` 绑定规则继续有效。
3. 不尝试把 GPUI 当作 Slint 的渲染后端，也不在一个进程里同时运行 Slint 和 GPUI。迁移期间保留两个独立的可执行壳，业务状态由共享的 UI 无关层管理。
4. 现有 Slint 桌面端在最终切换前继续可构建、可发布。GPUI 壳先作为不发布的独立应用原型存在，达到等价门槛后再替换 `apps/desktop`。
5. 本次不增加同步、Windows 提权、Linux polkit 或其他平台能力；只迁移现有桌面能力，并允许调整视觉风格。

## 2. 技术基线

### 2.1 依赖

| 依赖 | 版本策略 | 用途 |
| --- | --- | --- |
| `gpui` | `=0.3.0` | 窗口、元素树、实体状态、输入和无头测试 |
| `gpui_platform` | `=0.3.0` | macOS/Windows/Linux 原生平台后端，与 `gpui` 成对升级 |
| `gpui-component` | `=1.0.0` | 输入框、按钮、复选/开关、弹层、列表/表格、提示等组件行为和视觉体系 |
| 原生托盘库 | 阶段 0 验证后锁定精确版本 | macOS 状态栏图标和动态菜单；首选 `tray-icon`/`muda`，失败时回退到现有 `objc2` 直接实现 `NSStatusItem` |
| `objc2`、`objc2-app-kit` 等 | 沿用当前可用版本 | 登录项、系统外观观察、Dock/Tray 原生细节（如仍需） |

固定 `gpui` 与 `gpui_platform` 为同一版本，CI 增加 `cargo tree -d` 检查，避免出现两个 `gpui` 类型体系。组件层只通过应用自己的 `ui/components` 包装后使用，避免业务代码直接依赖组件库内部 API。`gpui-component` 不接受作为 GPUI 的 fork 或快照版本；实际应用只依赖官方 `gpui`/`gpui_platform` 0.3.0。

### 2.2 工具链

GPUI 官方不保证 MSRV，跟随最新 stable。因此桌面端的工具链策略改为“跟随最新 stable”，不再承诺 Rust 1.88；初始验证以 GPUI 0.3.0 上游开发工具链记录的 Rust 1.100.0 为下限。`core`、`system-client`、CLI 和 Helper 继续保留 Rust 1.88 的 MSRV。

`apps/desktop` 最终使用独立于 workspace 继承值的 `rust-version`。文档明确区分：

- core/CLI/Helper 开发：Rust 1.88+；
- 桌面端开发与发布：当前 stable，实际以 CI 和锁文件验证的版本为准。

### 2.3 待阶段 0 验证的原生能力

这些能力不能由渲染器或组件库自动提供，必须先写最小原型确认：

- 动态菜单、图标随浅色/深色菜单栏切换、显示/隐藏 Tray；
- 关闭主窗口到 Tray、重新打开时恢复同一应用状态；
- macOS 应用退出/Cmd+Q 可被 Helper 忙碌状态阻止；
- Tray 与 GPUI 共享事件循环且不会产生重复的 AppKit 生命周期；
- 中文输入法组合输入（marked text）、候选窗、Emoji/UTF-16 选区、复制粘贴；
- 模态层焦点陷阱、Esc/Enter、VoiceOver 可访问节点；
- GPUI 0.3 在当前 macOS 13+ 打包环境、无头测试环境中的构建与运行。

如果某个库在阶段 0 无法满足，必须在进入对应功能阶段前完成原生替代实现，不能用“暂时不保护”或“暂时不可退出”作为通过条件。

## 3. 目标架构

### 3.1 分层

```text
crates/core                数据、校验、计划、备份（不变）
crates/system-client       直接客户端与 Helper RPC（不变）
crates/desktop-app         新增：UI 无关的桌面状态、事务、命令与视图数据
apps/desktop-gpui          临时：GPUI 原型壳
  ├─ app                  GPUI 根实体、路由、窗口
  ├─ theme                浅色/暗黑/跟随系统主题与语义 token
  ├─ components           对 gpui-component 的封装与项目专用控件
  ├─ views                Profiles、Entries、Preview、Settings
  ├─ dialogs              确认、删除、导入、备份保留、Helper、重置
  ├─ native               Tray、窗口关闭/退出、AppKit、登录项等适配
  └─ assets               SVG/PNG/icns 与 GPUI 资源加载
apps/desktop               最终由 GPUI 壳接管；切换后删除 Slint 文件
```

### 3.2 UI 无关桌面层 `crates/desktop-app`

把现在散落在 `apps/desktop/src/main.rs` 中的业务编排、UI 状态和 Slint 回调迁移到此 crate。它不依赖 Slint、GPUI 或 AppKit，负责：

- 持有权威状态：`Storage`、`Document`、`ActivationState`、`DesktopPreferences`、当前选择、当前路由/设置分类、当前模态状态、登录项与 Helper 状态、待确认计划、待确认偏好修改、后台操作状态和通知；
- 提供显式命令：刷新、选择 Profile、修改启用集合、创建/编辑/删除 Profile 与记录、导入、生成预览、请求应用、提交确认、取消、修改偏好、恢复默认、安装 CLI、退出请求等；
- 执行全部需要顺序保证的事务：偏好修改的系统副作用/原子保存/回滚，计划确认前的磁盘重读和 `plan_id` 比对，Helper 忙碌门禁，成功后备份清理；
- 向 UI 输出不带 UI 框架类型的视图数据：Profile 列表、记录列表、差异行、当前模态描述、按钮可用性、状态文本和通知；
- 把耗时操作建模为带操作 ID 的任务：worker 只接收拥有所有权的输入并返回结果，不在后台线程接触 UI、窗口句柄或控制器可变引用；提交到 UI 线程时丢弃过期结果。

所有安全判断留在这一层，UI 禁用按钮只是第一道视觉提示。Tray、菜单、快捷键和窗口按钮都走同一套命令，不能各自实现一套写入条件。

当前散落的布尔弹层状态改为显式 `Modal` 枚举（一次只允许一个模态），避免新增 UI 后出现多个确认层叠加。当前 `main.rs` 中的计划绑定、偏好事务和 Helper 并发逻辑以现有实现为等价基准。

### 3.3 GPUI 壳

- 根视图持有 `desktop-app` 控制器；窗口销毁并重建时，业务状态和当前模态不丢失。
- 只保留瞬时 UI 状态在壳内，例如 hover、滚动位置、文本选区、焦点句柄和输入法 composition。
- 设置页、Profiles 页、只读差异查看器和确认层都由 GPUI 实体渲染；不再使用 Slint 属性同步或 `ModelRc`。
- 关闭策略、退出保护、Tray 入口和主窗口激活通过 `native` 模块实现，壳层不直接调用系统 hosts 或 Helper。
- 阶段 0 核实 GPUI 退出回调能否真正拒绝退出；若公开回调只用于清理/通知，则接管 AppKit 终止入口或平台层 quit hook。旧的 `WinitApplicationDelegate` 注入不再使用。

### 3.4 可保留的现有模块

`preferences.rs`、`login_item.rs`、`cli_install.rs` 的数据结构和事务语义可以迁移，分别放到 controller 或平台服务层；`system_preferences.rs` 的 AppKit KVO/通知观察可保留，回调改为通知 controller 或让壳刷新。

`SystemClient`、core 计划生成、备份和 Helper 均保持原样。剪贴板可改用 GPUI 原生接口，复制内容的来源仍由当前只读视图提供。

## 4. UI 风格与主题

### 4.1 风格方向

- 采用中性灰表面、清晰 1px 边框、克制的圆角和扁平按钮；不使用带绿色倾向的整套背景、边框、选中态或主操作色。
- 主操作、选中态、焦点环和开启的开关使用蓝色；绿色只作为成功状态和差异新增的语义颜色，不承担品牌色、主按钮或普通选中色。
- 主要布局保持信息密度：默认窗口 1080×760，最小窗口 900×620；保留舒适/紧凑密度设置和窄窗口响应式布局。
- 卡片/弹层圆角 8px，输入框和按钮圆角 6px；卡片用细边框和极轻阴影区分层级，不使用明显渐变。
- 字体使用系统 UI 字体（中文回退到 PingFang SC）和系统等宽字体。正文 13px，辅助文本 12px，说明文本 11px，页面标题约 20px/600；差异正文 12px 等宽。
- 保留“跟随系统 / 浅色 / 深色”三态主题和减少动态效果设置。组件动画默认 160ms，减少动态效果开启时为 0ms。

### 4.2 语义颜色 token

以下颜色替代现有 `apps/desktop/ui/theme.slint` 中的绿色体系。实现时在 GPUI 主题中定义同名语义 token，通过 `gpui-component` 的 `Theme`/`ActiveTheme` 适配，不在各视图中散落十六进制值。

| Token | 浅色 | 暗黑 | 用途 |
| --- | --- | --- | --- |
| `background` | `#F6F8FA` | `#0D1117` | 主窗口背景 |
| `sidebar` | `#FFFFFF` | `#010409` | 侧栏 |
| `surface` | `#FFFFFF` | `#161B22` | 卡片、正文容器 |
| `surface-raised` | `#FFFFFF` | `#1C2128` | 弹层、popover |
| `field` | `#FFFFFF` | `#0D1117` | 输入框背景 |
| `hover` | `#F3F4F6` | `#21262D` | hover/次级按钮背景 |
| `selected` | `#DDF4FF` | `#17324D` | 选中行、选中导航项 |
| `border` | `#D0D7DE` | `#30363D` | 默认边框 |
| `border-strong` | `#AFB8C1` | `#484F58` | 输入/分隔强调边框 |
| `text` | `#1F2328` | `#E6EDF3` | 主文本 |
| `text-secondary` | `#57606A` | `#B1BAC4` | 次级文本 |
| `text-muted` | `#626B77` | `#8B949E` | 说明、行号、弱提示 |
| `disabled` | `#8C959F` | `#6E7681` | 禁用内容 |
| `primary` | `#0969DA` | `#1F6FEB` | 主按钮填充、开关开启 |
| `primary-hover` | `#0550AE` | `#1859C9` | 主按钮 hover/active |
| `primary-foreground` | `#FFFFFF` | `#FFFFFF` | 主按钮文字 |
| `primary-soft` | `#DDF4FF` | `#132F4C` | 主操作弱背景、选中强调 |
| `focus` | `#0969DA` | `#58A6FF` | 焦点环 |
| `danger` | `#CF222E` | `#DA3633` | 危险按钮/危险文本 |
| `danger-hover` | `#A40E26` | `#B62324` | 危险按钮 hover |
| `danger-soft` | `#FFEBE9` | `#3C1618` | 危险提示背景 |
| `success` | `#1A7F37` | `#3FB950` | 成功状态和成功图标 |
| `warning` | `#9A6700` | `#D29922` | 警告状态和提示 |
| `overlay` | `#1F232866` | `#010409CC` | 模态遮罩 |

主线为常见中性灰底 + 蓝色操作色。浅色和暗黑使用相同的语义关系，暗黑不是简单反色；主文本、次级文本和关键操作在各自背景上按 WCAG AA 普通文本 4.5:1 校验。关键组合已核算：浅色主文本约 14.8:1、次级文本约 6.0:1、辅助文本约 5.1:1、主按钮约 5.2:1；暗黑主文本约 16.0:1、次级文本约 8.8:1、主按钮约 4.6:1、危险按钮约 4.6:1。

### 4.3 差异查看器颜色

| Token | 浅色 | 暗黑 | 用途 |
| --- | --- | --- | --- |
| `diff-add-bg` | `#DAFBE1` | `#12261E` | 新增行背景 |
| `diff-add-text` | `#116329` | `#7EE787` | 新增行文本 |
| `diff-remove-bg` | `#FFEBE9` | `#3C1618` | 删除行背景 |
| `diff-remove-text` | `#82071E` | `#FFA198` | 删除行文本 |

## 5. 组件策略

优先采用 `gpui-component` 1.0.0 的既有行为，避免自行实现 IME、焦点和可访问性：

| 界面需求 | 首选实现 | 项目侧责任 |
| --- | --- | --- |
| 输入框、搜索、密码样式、单行/多行输入 | `gpui-component` Input/Textarea | 校验、错误文案、禁用、可访问名称 |
| 按钮、图标按钮、链接按钮 | `gpui-component` Button | 语义变体、Tray/菜单共用命令 |
| 复选、开关、单选、分段控件 | 组件库控件 | 业务状态、防止直接写系统 |
| 模态、确认、popover、tooltip、toast | 组件库 overlay/toast 或 GPUI 原语 | 单一模态约束、焦点陷阱、Esc/Enter、目标冻结 |
| Profile 与记录列表 | 组件库虚拟列表/表格或 GPUI `uniform_list` | 稳定行 ID、选择状态、可访问语义 |
| 差异查看器 | GPUI 元素 + 虚拟列表 + 自定义行装饰 | 行号、换行、水平裁切、复制、只读边界 |
| Tray 与菜单 | `tray-icon`/原生 AppKit 封装 | 动态菜单、图标外观、回主线程派发 |

自绘只用于现有组件库无法表达的部分，尤其是只读差异行、图片/图标和危险操作视觉。若第三方组件缺少关键行为，先在 `ui/components` 中封装修复；不把组件库的 `EventEmitter` 或内部句柄暴露给 controller。

## 6. 安全语义与回归清单

这些规则在迁移中不可弱化，必须有自动化或真实原生验收覆盖：

1. 编辑 Profile、开关启用、导入记录、Tray 选择 Profile 都不隐式写系统 hosts。
2. 确认应用时重新从磁盘读取 Document、activation 和计划输入，确认的 `plan_id` 必须与最新预览一致；外部修改使旧批准失效，不自动重试。
3. 模态打开期间，主窗口、菜单、Tray 和后台命令不能叠开写入；删除对象和待确认偏好修改在打开时冻结，提交时再次校验。
4. 偏好更新保持“前置校验 → 登录项系统副作用 → 原子保存 → 成功替换状态/失败回滚并校准登录项状态”的顺序；损坏偏好和 activation 继续失败关闭。
5. Helper 忙碌时禁止重复提交、禁止退出；应用失败不自动重试，已有成功结果不得被后续刷新覆盖。
6. 只有成功应用后才清理备份；修改备份保留偏好不立即删除文件。
7. 关闭窗口到 Tray 与退出策略保持现有联动；Tray 隐藏时不留下无界面的常驻进程；Cmd+Q、Dock 退出和 Tray 退出使用同一 Helper 忙碌保护。
8. 与系统文件相关的一切测试只使用临时 `CRABHOSTS_HOME`/`CRABHOSTS_HOSTS_FILE`；不使用真实 `/etc/hosts`，不隐式提权。

对应现有实现基准：计划绑定在 `apps/desktop/src/main.rs` 的 `confirmed_plan_for_apply`，偏好事务在 `commit_preferences`，退出保护在 `request_quit`，窗口关闭策略在 `configure_window_close`。这些实现最终迁入 controller 或 native 模块，不复制到多个 UI 入口。

## 7. 测试策略

### 7.1 分层

- **核心/系统客户端**：原测试全部保留。
- **desktop-app controller 测试**：用临时 storage 和测试平台适配器覆盖计划绑定、损坏偏好/activation、偏好回滚、Helper 忙碌、备份清理和模态门禁；这是 UI 测试之外的第一道安全网。
- **GPUI 无头测试**：使用 `test-support`、`#[gpui::test]`、`VisualTestContext` 和模拟点击/键盘/文本输入，覆盖主要 UI 流程、焦点顺序、禁用态、模态、主题切换和 900×620 布局。
- **macOS 原生验收**：Tray 动态菜单、关闭到菜单栏/恢复、Cmd+Q 忙碌保护、中文 IME、VoiceOver、登录项、Finder 打开备份、CLI PATH 安装，以及签名 `.app` 中的 Helper 安装/调用/失败路径。

现有 11 个 Slint UI 流程测试必须按断言语义移植，不能只重画界面后删除。GPUI 测试会重写驱动方式，但保留“真实控件动作、临时文件字节不变、错误/禁用/取消/保存失败/陈旧计划”等断言。

最终切换后，GPUI 测试作为桌面端常规测试运行，不再需要当前为 Slint 测试后端保留的 `ui-tests` 工具链开关；`gpui/test-support` 只作为 dev-dependency 启用。旧 Slint 生成代码和测试后端在切换完成后删除。

### 7.2 CI

- 保留格式化、Clippy、workspace 测试和 core/CLI 的 Rust 1.88 兼容检查。
- 桌面端使用最新 stable，在 Ubuntu 上安装 GPUI/GPUI Component 所需系统依赖并运行无头测试；在 macOS 上构建 GPUI 桌面端。
- 增加重复版本检查：`gpui`/`gpui_platform` 与组件库解析到同一套 GPUI 版本。
- 签名、公证、Tray、IME 和辅助功能验收不假设由 Ubuntu CI 覆盖，仍纳入真实 macOS 验收记录。

## 8. 实施阶段与通过门槛

按依赖顺序推进，不以日期倒推跳过门槛。阶段之间允许并行准备素材，但后一阶段的功能不能绕过前一阶段的门禁。

### 阶段 0：技术门原型

建立不发布的 `apps/desktop-gpui`，锁定上述依赖，验证：

- GPUI 0.3 + `gpui-component` 1.0 的构建、主题、输入、弹层和测试；
- 一个 Tray 原型、关闭/重开窗口、退出请求拒绝；
- 中文输入组合、焦点和可访问树；
- 无头测试在 CI 环境运行。

**通过条件**：这些能力都有明确、可维护的实现路径；Tray/退出门禁的库方案若不可用，原生替代方案已写出并验证。不能以 UI 外观作为阶段 0 通过依据。

### 阶段 1：抽离 `crates/desktop-app`

把当前 `main.rs` 的业务编排、状态和事务迁移到 UI 无关 crate，补齐 controller 测试，并让当前 Slint 壳也改为调用它作为等价性验证。

**通过条件**：现有 Slint 行为和安全断言不退化；controller 可在不启动任何 UI 的情况下覆盖计划确认、激活、偏好、删除和 Helper 忙碌场景。

### 阶段 2：GPUI 壳、主题与设置

实现根实体、窗口/路由、模态基础设施、主题系统、设计 token、设置四页、外观切换、减少动态、登录项、CLI PATH 和偏好事务。

**通过条件**：浅色/暗黑/跟随系统切换即时生效；900×620 与 1080×760 无裁切；偏好文件 schema 与字节兼容；损坏文件不回写；设置事务测试通过。

### 阶段 3：Profile、记录与只读预览

实现侧栏 Profile、多 Profile 启用、记录增删改/选择/批量操作、Helper 状态、系统 hosts 导入、只读差异预览和全屏查看器。

**通过条件**：所有编辑只改变 Profile 数据；所有激活集合只更新本机 activation；预览不生成写入副作用；按稳定 ID 删除；中文输入和超长 diff 行为通过。

### 阶段 4：确认、应用、Tray 与生命周期

实现应用确认层、`plan_id` 重校验、Helper 异步应用、备份清理、Tray 动态菜单、关闭到 Tray、Cmd+Q/Dock 退出门禁和错误恢复。

**通过条件**：Tray 的“应用…”只打开确认层；Helper 忙碌时不能退出或重复提交；外部状态变化使批准失效；失败不自动重试；关闭/恢复和退出路径通过真实 macOS 验收。

### 阶段 5：测试、打包与切换

补齐 GPUI 测试和可访问性验证；修改 `scripts/package-macos.sh` 以构建 GPUI 产品；用签名包验证 Helper；切换 `apps/desktop` 的实现，删除 Slint 依赖、`build.rs`、`.slint` 文件、生成代码和旧测试后端。

**通过条件**：

- 保持 Bundle ID `dev.crabhosts.desktop`、可执行文件名 `CrabHosts`、偏好/激活/备份路径、CLI 查找路径和 Helper 标识不变；
- 格式检查、Clippy、core/CLI/Helper 测试、desktop controller 测试、GPUI UI 测试和签名应用原生验收通过；
- 新的 `.app`/DMG 重新签名、公证并通过 Gatekeeper 检查；
- 文档已不再把 Slint 描述为当前桌面实现；
- 旧 Slint 版本仍作为上一个发布物可回退；切换后的用户数据不需要迁移格式。

## 9. 切换后需要同步的文档

- `README.md`：桌面技术栈、Rust 工具链、UI 测试命令和主题说明；
- `AGENTS.md`：项目地图与桌面 UI 代码位置；
- `docs/desktop-tray-settings.md`：Tray、退出保护、偏好事务、原生验收边界；
- `docs/desktop-diff-viewer.md`：GPUI 查看器实现与已知限制；
- 本文件：状态从“待实施”更新为实际进度和验收证据。

## 10. 计划内默认决定

以下决定已经按“常见浅色/暗黑、中性灰 + 蓝色、绿色仅语义成功”的方向确定；若后续要改成其他主色，只需替换语义 token，不应影响业务层：

1. 采用 `gpui`/`gpui_platform` 0.3.0 + `gpui-component` 1.0.0，版本精确锁定、成对升级。
2. 组件库作为交互基础，业务只用 `ui/components` 的封装；差异查看器和少量复杂视图用 GPUI 原语。
3. 桌面端跟随最新 stable，core/CLI 保持 1.88 MSRV。
4. Tray 首选跨平台托盘库；阶段 0 验证失败则使用原生 `NSStatusItem`，不放弃动态菜单或退出保护。
5. UI 重做允许改变视觉和布局密度，但不改变数据、权限、系统写入确认和安全失败关闭规则。

## 11. 实施进度

### 2026-12-18：阶段 0 原型已落地

新增临时原型 `apps/desktop-gpui`，不改变现有 Slint 应用的构建和发布入口。已验证：

- 官方 `gpui`/`gpui_platform` 0.3.0 与 `gpui-component` 1.0.0 可共同构建；`cargo tree -i gpui` 只有一套 GPUI，桌面端工具链为 Rust 1.100.1。
- `gpui_component::init`、`Root`、Input、Button、Switch、Tag、AlertDialog 和嵌入图标资源均在真实 macOS 窗口工作。
- 新配色在系统暗黑、手动浅色和手动暗黑下即时生效；明确选择浅色/暗黑时原生标题栏通过 `set_window_appearance` 同步，遮罩使用正确 RGBA，不再出现旧绿色主题或不透明背景。
- GPUI Component 输入框可写入并提交 IP、Hostname、中文备注；只有非空表单才可提交，`Hostname` 校验使用 `crabhosts-core`。
- 删除确认层使用组件 overlay，支持点击遮罩外路径、Esc 关闭，打开期间目标行冻结在打开时的值；真实可访问性树可见 dialog 和按钮。
- Cargo 的 macOS 运行器为 GPUI 原型生成独立开发 `.app`（Bundle ID `dev.crabhosts.desktop.gpui-dev`）；窗口关闭后进程继续存活，菜单重开/`open` 触发 macOS reopen 后窗口重建且内存状态保留。
- 应用菜单与 `Cmd+Q`/`Cmd+,` 生效。开启“模拟 Helper 忙碌”后 `Cmd+Q` 被阻止并显示状态；关闭模拟后 `Cmd+Q` 正常退出。已在 `GPUIApplicationDelegate` 上安装原生 `applicationShouldTerminate:` 守卫，但由系统注销/Activity Monitor 等发起、绕过 GPUI 动作的终止路径仍需在签名应用中做原生验收。
- 已通过 `cargo fmt`、`cargo clippy -p crabhosts-desktop-gpui --all-targets -- -D warnings`、`cargo test -p crabhosts-desktop-gpui`（3 项测试）和 `cargo check --workspace`。

仍未完成或无头测试无法替代、需要在后续真实环境中验收的项目：

- 菜单栏托盘图标在真实用户桌面上的可见性、点击展开菜单以及三个菜单项的实际鼠标命中；当前执行环境的屏幕采集未呈现系统菜单栏右侧状态区，但 `tray-icon` 0.28 创建成功、图标解码成功，且托盘命令 ID 映射有单元测试。
- 真实中文输入法组合输入（marked text/候选窗）与 VoiceOver 焦点追踪；已确认中文文本渲染、粘贴和可访问字段树。
- 签名 `.app` 中的 Helper 安装/调用和公证链路（阶段 5）。

下一步进入阶段 1：把 `PrototypeApp` 中的业务状态与操作抽成 `crates/desktop-app` 的 UI 无关控制器，先覆盖计划绑定、偏好事务、删除确认、激活集合和 Helper 忙碌边界，再让 GPUI 壳只保留展示与输入。

### 2026-12-19：阶段 1 控制器基础已落地

- 新增 `crates/desktop-app`。`preferences.rs`、`login_item.rs`、`cli_install.rs` 从 `apps/desktop/src` 迁入该 crate，现有 Slint 桌面端改为直接依赖同一份实现；`cargo test -p crabhosts-desktop --features ui-tests` 的 14 项测试仍通过。
- 新增 `DesktopController`：Profile/记录编辑、设备本地激活集合、计划预览、确认/重绑 `plan_id`、授权后执行（`AuthorizedApply` 只能由 `begin_apply` 产生）、应用后刷新与备份清理、偏好确认/回滚/损坏文件失败关闭、Helper 忙碌阻塞退出，以及视图投影（Profile/Entry 列表）。
- 控制器、偏好和 CLI 安装测试覆盖：Profile/记录编辑不写 hosts、激活集变更不写 Document 且撤销旧确认、外部 hosts/Profile 变化使批准失效、Helper 忙碌阻止授权、确认后只在隔离 hosts 上应用并清理备份、损坏 activation 失败关闭、陈旧记录编辑不覆盖外部修改、偏好降级需确认且损坏文件不被普通修改覆盖。共 20 项测试通过。
- **阶段 1 执行调整**：暂不把现有 Slint 回调逐个改为调用控制器。该壳已进入替换倒计时，双份接线会增加误导性工作量；控制器先以独立安全测试验证，GPUI 壳接入时再以等价 UI 流程回归覆盖。阶段 1 的最终等价性验收因此顺延到 GPUI 壳功能完成时，而不是把 Slint 回接作为前置条件。
- 仍需在 GPUI 接入前补齐：控制器中的显式模态状态（当前仅强制 pending plan/偏好确认约束，视图是否可见仍由壳管理）、GPUI 的 `InputState`/对话框全面接入控制器，以及 Helper 发现/注册事务的控制器化。

### 2026-12-19：阶段 2 的部分接入——GPUI 壳改走真实控制器与数据

- `apps/desktop-gpui` 新增对 `crates/desktop-app` 的依赖；启动时由 `Storage::from_env()` 构造 `DesktopController` 并执行 `refresh()`，沿用现有偏好、Profile、激活和 hosts 路径，不在壳内另建格式。开发验证固定使用临时 `CRABHOSTS_HOME` 与 `CRABHOSTS_HOSTS_FILE`。
- GPUI 的 Profile 创建/选择、多 Profile 激活、记录添加/禁用/按稳定 ID 删除、预览、确认后应用、备份、偏好主题、减少动态、登录项、Tray 显示、关闭动作和备份保留上限均已接到 `DesktopController`/`DesktopPreferences`。确认层只持有控制器返回的确认对象；取消会调用新的 `cancel_apply_confirmation`，授权仍只能由 `begin_apply` 产生。
- 修复 GPUI Component 开关的关闭态颜色：`theme.switch` 改为中性 `border_strong`，蓝色只保留给已开启状态；差异为空时不再误显示“暂无启用记录”。
- 新增仅供调试构建显示的“模拟 Helper 忙碌”开关，驱动控制器与原生退出守卫。真实 macOS 窗口已验证：
  - 空配置启动 → 新建 Profile → 添加中文备注记录，`profiles.json` 落盘且 hosts 字节不变；
  - 激活只写 `activation.json`；预览只读；确认后写入隔离 hosts、生成备份，控制器报告备份 ID；
  - 主题切到暗黑、登录项/Tray/关闭动作/备份上限写入 `preferences.json`，重启后主题与数据保留；
  - 关闭窗口后进程保留、通过 macOS reopen 重建窗口；将关闭动作设为退出后关闭窗口会结束进程；
  - 忙碌模拟下 `Cmd+Q` 被阻止并显示状态；关闭动作设为退出时关闭窗口同样被阻止，结束模拟后正常退出。
- 回归证据：`cargo test -p crabhosts-desktop-app` 22 项通过；`cargo test -p crabhosts-desktop-gpui` 3 项通过；`cargo clippy -p crabhosts-desktop-gpui --all-targets -- -D warnings`、`cargo fmt --all -- --check` 通过。
- 阶段 2 仍未完成：GPUI 尚未实现 Profile 删除、记录编辑、系统 hosts 导入、全屏差异查看器、完整设置四页与密度/其他偏好、Helper 状态/安装/CLI PATH 事务和 Tray 动态菜单；这些进入后续阶段。模态可见性目前仍由壳管理，控制器只强制业务约束；GPUI 的 `InputState`/对话框已接入控制器，但不是所有原有操作都已迁移。

### 2026-12-19：GPUI 壳视觉重做（保持中性灰 + 蓝色板）

- 只改展示层：`crates/desktop-app` 的命令、事务和安全判断没有变化。`apps/desktop-gpui` 新增 `widgets.rs`（卡片、文字层级、空状态、分段控件、设置行、差异块），并重做 `app.rs` 的侧栏、页头、记录表格、差异预览、设置页与状态栏。
- 侧栏改为“Profile 列表即导航”：整行承载选中与悬停背景，条目显示记录数和启用开关；设置与主题切换收进侧栏底部，页头只保留刷新、生成预览和应用启用组合。
- 记录表格补齐表头、等宽 IP/Hostname、停用行弱化、行悬停和图标化的删除按钮。差异预览按新增、删除、区块着色，显示行号与增删统计，生成预览后自动滚动到预览卡片。错误与警告在状态栏用颜色和图标区分。
- `theme.rs` 补齐第 4.2 节的语义 token（含差异色）；组件基准字号调整为 15px，使按钮和输入框落在 13px 正文。图标改用 `AllAssets` 完整 Lucide 目录，并新增内嵌的 128px 应用图标 `assets/app-icon.png`。
- 真实 macOS 窗口已验证：浅色与暗黑、1080×760 与 900×620、列表、预览、设置、空状态、添加记录、删除与确认应用弹窗。验证全程使用临时 `CRABHOSTS_HOME`/`CRABHOSTS_HOSTS_FILE`，未触碰真实 hosts。
- 回归证据：`cargo fmt --all -- --check`、`cargo clippy -p crabhosts-desktop-gpui --all-targets -- -D warnings`、`cargo test -p crabhosts-desktop-gpui`（6 项）、`cargo test -p crabhosts-desktop-app`（22 项）通过。
- 未覆盖：鼠标悬停只做了局部验证；VoiceOver 与中文输入法组合输入仍按阶段 0 的验收项待真实环境确认；完整图标目录会增大二进制体积，后续可按实际使用的图标裁剪。

### 2026-12-19：0.2.0 安装包切换为 GPUI 壳（阶段 5 部分）

- 按用户要求，`scripts/package-macos.sh` 改为构建 `crabhosts-desktop-gpui` 并放入 `Contents/MacOS/CrabHosts`；Bundle ID、可执行文件名、CLI 路径和 Helper 标识不变。`README.md` 与 `AGENTS.md` 已同步说明旧 Slint 壳保留回退。
- 构建需要 Rust 1.100.1 和 Xcode Metal Toolchain。已通过 `cargo fmt --all -- --check`、非 GPUI workspace 的严格 Clippy 与测试、GPUI 的 Clippy 和 6 项测试。
- 重新生成并公证 `CrabHosts-0.2.0-macos-arm64.dmg`：`.app` 提交 `4d441923-3ade-438d-bb17-808b860a7af9`、DMG 提交 `494724a2-01be-4330-8245-b2014c9cbc69` 均为 `Accepted`，Gatekeeper 与 `stapler validate` 通过；SHA-256 为 `6c4d3b3a0c6e047169cbd504cb12e3c46a777af4ae75c4f41c1fdd3c3dcf15ed`。
- 阶段 5 仍未完成：`apps/desktop` 的 Slint 依赖/代码未删除；GPUI 壳尚未接入 Helper 安装/状态、Profile 删除、记录编辑、系统 hosts 导入、全屏差异查看和完整设置；真实签名包中的 Helper 安装/调用验收未进行。本次仅为安装包入口切换，不代表阶段 5 等价验收通过。
