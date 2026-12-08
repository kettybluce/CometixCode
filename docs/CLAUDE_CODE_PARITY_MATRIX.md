# Claude Code 功能对照清单

> 审计时间：2026-11-21（Asia/Shanghai）
> Cometix 对照基线：`966326b`（实现 MCP login/logout 之前的 `fork/master`）
> Claude 基线：本机 `claude --version` = `2.1.329 (Claude Code)`
> 官方参考：`https://code.claude.com/docs/en/cli-reference.md`、`commands.md`、`settings-reference.md`、`changelog.md`
>
> 2026-11-25 续查：目标版本更新为 **2.1.332**，npm 官方 registry 与本机 CLI 已交叉核对；周末提交已合入至 `5ad47ae`。下方原始审计仍以 2.1.329 为基线，不能直接当作 2.1.332 的验收结果。推进顺序、资源限制和比较方法见 [WORK_PLAN.md](WORK_PLAN.md)。原版版本/help/changelog 快照及本轮验证证据保存在 `.tmp/parity-20261125/`。
>
> 2026-11-29：官方参考二进制已恢复为 **2.1.332**（此前 npm 包自更新缺原生可选依赖、`bin/claude.exe` 为 stub；已补装 `@anthropic-ai/claude-code-win32-x64@2.1.332` 修复）。据此复验发现：既有 plugin 实现对照的是 2.1.316，2.1.332 存在 drift（如 `plugin list` 新增 Built-in plugins 段与 `readFromFolder`/`folderVersion`/`lastUpdated` 等），详见 `plugin` 行注与后续逐项复验。

## 2.1.330–2.1.332 增量检查

下列项目来自官方 changelog，当前作为待验收条目。已有相似代码不自动等于新版行为已完成。

| 版本 | 增量或修复范围 | 本轮状态 |
|---|---|---|
| 2.1.332 | MCP server skills（`server:skill`）、`PreSkillShellCommand` hook 与 inline shell 拒绝 | 未执行；原有 MCP skill producer 缺失仍需关闭 |
| 2.1.332 | FIFO 读取 20 秒截止、hook 无限输出/超长日志截断、长 wildcard/长 @-mention 防冻结 | 未执行；需要有时间与内存上限的异常输入回归 |
| 2.1.332 | compaction 连续失败后的最后重试、输出截断后的短摘要恢复 | 未执行；需真实状态转换用例 |
| 2.1.332 | stdio MCP 输出洪泛、SSE 断流换 endpoint 恢复、task ID 长度 1024 | 未执行；不能以普通连接通过替代 |
| 2.1.332 | 会话损坏行、长历史恢复、`/stats`、多工具启动与 print 内存改进 | 未执行；纳入功能与性能共同负载 |
| 2.1.332 | auth 持久化失败 exit 1、NotebookEdit 类型变更、TaskGet blocker 与任务并发更新 | 未执行；分别记录文件/任务副作用 |
| 2.1.332 | Bedrock/Vertex/Foundry 模型别名、allowlist 与 fallback；Remote Control/IDE/Code Mode 修复 | 未执行；provider 与外部宿主分开验收 |
| 2.1.331 | doctor API connectivity、response compression 开关、plugin optionalDependencies | 未执行；现有 doctor 核心文本报告不覆盖新增 connectivity |
| 2.1.331 | MCP malformed reply 截止、compact XML 摘要、hooks 与短终端布局等修复 | 未执行；逐项展开官方 changelog 用例 |
| 2.1.330 | 官方 changelog 增量 | 快照已保存，逐条映射未完成 |

本表是增量索引，详细覆盖仍须逐条映射 changelog；不代表上列几个分组已覆盖全部发布变更。

## 状态定义

- **已实现**：入口、核心行为、错误边界和持久化/输出契约均已覆盖，并有本仓库测试证据。
- **部分实现**：能解析或有局部运行路径，但缺少官方完整行为、平台集成、错误边界或真实链路。
- **缺失**：当前没有可用实现，或 CLI 明确以 `Unimplemented` 退出。
- **关闭/源缺失**：代码存在，但官方功能需要账户、服务端、GrowthBook、闭源运行时或当前参考源码没有实现；不能标为已完成。
- **不适用**：仅在 Claude Desktop、VS Code、企业网关等外部宿主提供的能力；仍记录接口边界，不把它误算为 CLI 已完成。

“能解析参数”不等于“功能已实现”。每个条目必须通过正常路径、异常路径和真实副作用/输出回读后才能改为“已实现”。

## 总体结论

当前仓库已经有较完整的本地 TUI、基础 Agent loop、文件/命令工具、MCP runtime、权限、hooks、skills、插件加载和部分团队任务实现；但与 `2.1.329` 的一比一行为仍有大块缺口。最明显的缺口不是单个 MCP 命令，而是：

1. 顶层 CLI 仍有大量新参数和子命令未接入。
2. `auth` 的真实 OAuth 登录/撤销，以及 `plugin`、后台 agent 管理等 shell 子命令没有完整实现。
3. 新版 bundled skills、dynamic workflows、cloud/Remote Control、background supervisor、worktree/tmux、sandbox policy 仍是局部路径或空实现。
4. settings schema 只有约 91 个 Rust 顶层字段，而官方设置参考已超过 249 个条目；字段数量不是完成度指标，但可以直接证明配置面尚未一比一覆盖。
5. 仓库内仍有明确的 `TODO(parity)`、`TODO(port)`、`not ported`、`generated-stub` 和 safe-stub 代码，必须逐项关闭或明确标注关闭原因。

## 一、顶层 CLI 启动面

### 1.1 已有且需要继续做行为回归

| 参数 | 当前状态 | 代码证据/差异 |
|---|---|---|
| `-v`, `--version` | 部分实现 | `src/cli/dispatch.rs` 可退出，但版本文案和官方版本生命周期尚未对齐 |
| `-h`, `--help` | 部分实现 | `src/cli/config.rs` 是手写帮助，缺少 2.1.329 的完整隐藏/高级参数 |
| `-d`, `--debug`, `--debug-file`, `--debug-to-stderr`, `--verbose` | 部分实现 | 参数和日志入口存在，过滤语义、文件轮转、输出契约需实测 |
| `--bare` | 部分实现 | 写入 `CLAUDE_CODE_SIMPLE`，但需验证官方跳过 hooks/LSP/plugin sync/auto-memory/CLAUDE.md/MCP 等完整集合 |
| `-p`, `--print` | 部分实现 | `src/cli/print.rs` 已有完整骨架，需逐项核对 SDK/headless 行为 |
| `--output-format text/json/stream-json` | 部分实现 | 结构化输出已有，hook/task/partial/subagent 事件仍需一比一回归 |
| `--input-format`, `--json-schema` | 部分实现 | schema 校验和错误退出需要对照官方边界 |
| `--include-partial-messages`, `--replay-user-messages` | 部分实现 | 只覆盖部分 stream-json 路径 |
| `--model`, `--effort`, `--thinking`, `--max-thinking-tokens` | 部分实现 | 本地模型/effort 逻辑较完整，新模型能力和 provider 差异未全验 |
| `--fallback-model` | 部分实现 | 当前单字符串投影；官方支持按顺序的逗号列表和重试策略 |
| `--max-turns`, `--max-budget-usd`, `--task-budget` | 部分实现 | 有预算字段，但需验证子 agent、恢复、超预算终态 |
| `--permission-mode`, `--dangerously-skip-permissions`, `--allowedTools`, `--disallowedTools`, `--tools` | 部分实现 | 权限引擎较完整，CLI 值域、模式循环和 headless prompt 行为需回归 |
| `--permission-prompt-tool` | 部分实现 | stdio bridge 已接入；MCP 连接等待、返回 schema、deny 边界未全验 |
| `--disable-slash-commands` | 部分实现 | 有设置入口，需确认 skills、commands、MCP prompts 是否全部关闭 |
| `--resume`, `--continue`, `--from-pr` | 部分实现 | 本地恢复和 picker 存在；跨目录/后台 session/运行中 attach/PR 过滤不完整 |
| `--system-prompt*` | 部分实现 | 文本和文件已有；system prompt snapshot/dynamic boundary 未实现 |
| `--mcp-config`, `--strict-mcp-config`, `--mcp-debug` | 部分实现 | 启动加载存在，连接等待、managed MCP、错误提示需要回归 |
| `--setting-sources`, `--settings`, `--add-dir` | 部分实现 | JSON/path 入口存在；regular-file/2 MiB/来源合并/目录校验需对齐 |
| `--agents`, `--agent`, `--plugin-dir` | 部分实现 | 本地加载路径有；`--print --agents <file>`、严格校验、zip/目录语义需补齐 |
| `--chrome`, `--no-chrome` | 部分实现 | 只有启动开关和部分 UI，完整 Chrome/browser transport 未闭环 |
| `--session-id`, `--fork-session` | 部分实现 | print 路径有逻辑；交互路径仍在 `unimplemented_reasons()` 中拒绝 |
| `--worktree`, `--tmux` | 缺失 | `src/cli/config.rs` 明确归为 `Unimplemented` |
| `--bg`, `--background` | 缺失 | 只有内部 task 数据结构，没有官方 supervisor/worker 生命周期 |
| `--remote` | 缺失 | 仅作为 remote 标记，不等价于官方 cloud session |

### 1.2 2.1.329 官方已有、Cometix 缺失的参数

以下参数必须从 parser、启动状态、帮助、错误边界和实际行为逐项补齐：

| 参数 | 官方行为 | 当前状态 |
|---|---|---|
| `--advisor <model>` | 启用 advisor 模型 | 已实现：解析 `--advisor`/`--advisor=` 并 trim/忽略空值，启动时投影到 `AppState.advisor_model`，优先于 settings/experiment 来源；有效性校验仍由 `/advisor` 命令的 `is_valid_advisor_model` 承担。有 parser 与投影单测；真实 advisor 查询链未在机验收 |
| `--allow-dangerously-skip-permissions` | 将 bypassPermissions 加入交互模式循环，但不立即启用 | 已实现：解析为独立 flag，启动时经 `set_bypass_permissions_mode_available_from_cli` 仅设置 `is_bypass_permissions_mode_available`，不切换初始 mode；遵守组织/设置禁用门。有 parser 与 availability 单测；Shift+Tab 循环行为由既有 `get_next_permission_mode` 覆盖 |
| `--append-subagent-system-prompt` | 为所有子 agent 追加 prompt | 缺失 |
| `--append-subagent-system-prompt-file` | 从文件追加子 agent prompt | 缺失 |
| `--autocompact <auto\|tokens>` | 设置本次会话 auto-compact window | 部分验证（2.1.332 候选）：共享纯解析器取消 1M 上限，接受分数 k/M、数字前缀与观察到的千分分隔，拒绝超出 JS safe integer 的值；`auto` 清除继承覆盖。47 个纯模块测试通过，其中重放 92 条原版接受/拒绝样本；真实 CLI/环境副作用待完整构建，边缘值最终 token 数未全验。见 [CLI_MCP_ACCEPTANCE.md](CLI_MCP_ACCEPTANCE.md) |
| `--ax-screen-reader` | 无边框、无动画的屏幕阅读器输出 | 已实现：解析后在 dispatch 设置 `CLAUDE_CODE_ACCESSIBILITY=1`，复用既有 TextInput 无障碍渲染门禁。有 parser 与 dispatch 单测；完整扁平化/去动画渲染仍由现有 accessibility 渲染路径承担，未做像素级验收 |
| `--betas <betas...>` | API key 请求 beta headers | 已实现：variadic 解析（含 `--betas=` 形式）→ `ANTHROPIC_BETAS` 逗号拼接 + 缓存失效；`utils/betas.rs` 的 `get_all_model_betas` 已读取该变量。有 parser 与 dispatch 测试；真实 API 请求头未在本机抓包验收 |
| `--brief` | 启用 SendUserMessage/brief 能力 | 已实现：解析 `--brief` 后在 dispatch 设置 `CLAUDE_CODE_BRIEF=1` 并直接置位 `USER_MSG_OPT_IN`，复用既有 BriefTool/brief system prompt 能力。有 parser 与 dispatch 单测 |
| `--channels <plugin:...>` | 监听 MCP channel notifications | 已实现（CLI 接入）：解析 `--channels`/`--channels=` 变长（空格分隔），token 含 `@` 归为 plugin 条目（name@marketplace）、否则为 server 条目，写入 `bootstrap::state::set_allowed_channels`。有 parser 与 dispatch 状态单测。运行期 channel 通知注册消费待核 |
| `--cloud [description\|session_id\|url]` | 创建或继续 cloud session | 缺失 |
| `--correlation-id <id>` | SDK/宿主关联标识 | 缺失 |
| `--dangerously-load-development-channels` | 开发 channel 调试开关 | 部分实现（CLI 接入）：解析变长 token，写入 dev=true 的 channel 条目并置位 `set_has_dev_channels(true)`；运行期 dev-channel 交互式确认/org 策略门禁待核 |
| `--desktop` | 转到 Claude Desktop | 缺失 |
| `--enable-auto-mode` | 启用 auto mode | 已实现：解析后在 dispatch 置位 `auto_mode_state` 的 CLI opt-in flag，`has_auto_mode_opt_in_any_source()` 与权限启动流程读取该 flag；feature gate 仍决定是否真正可用。有 parser 与 dispatch 单测 |
| `--environment <id>` | 在 self-hosted cloud environment 创建会话 | 缺失 |
| `--exclude-dynamic-system-prompt-sections` | 将机器动态上下文移到首条 user message | 缺失 |
| `--exec` | 后台 shell job 模式 | 缺失 |
| `--file <file_id:path...>` | 启动时下载文件 | 缺失 |
| `--forward-subagent-text` | stream-json 转发子 agent 文本/思考块 | 缺失 |
| `--ide` | 启动时连接唯一 IDE | 缺失 |
| `--include-hook-events` | stream-json 输出 hook 生命周期事件 | 已实现：解析后在 dispatch 调用 `set_all_hook_events_enabled(true)`，`should_emit_hook_event` 据此放行全部已知 hook 事件，复用既有 hook 事件总线与 stream-json 输出。有 parser 与 dispatch 单测 |
| `--metadata key=value` | 给 self-hosted orchestrator 的会话 metadata | 缺失 |
| `-n`, `--name` | 会话显示名、resume 名称和终端标题 | 已实现：解析 `-n`/`--name`/`--name=`/`-nshort`，启动时经 `apply_cli_session_name` 写入持久化 custom title + agent name（resume 可见）与内存标题缓存（终端标题/prompt bar）；空/空白名忽略。有 parser 与 session-name 应用单测 |
| `--permission-prompts host\|none` | headless prompt 的回答者策略 | 已实现：解析并校验 `host`/`none`（大小写敏感，非法值含 `--version` 路径都 exit 1，错误文案与官方一致）。`host` 启用 SDK stdio 权限桥（要求 `--output-format=stream-json`），`none` 走无 resolver 的 deny-all 默认路径。有 parser 与 dispatch 单测 |
| `--plugin-url <url>` | 本次会话下载 zip plugin | 缺失 |
| `--prompt-suggestions [value]` | stream-json 输出预测的下一条 prompt | 部分验证（2.1.332 候选）：大小写不敏感接受 true/false/1/0/yes/no/on/off；可选值消费下一非 flag token，非法值报错，按参数顺序保留 version/help 短路。纯 parser 已验；dispatch 将别名规范化成 true/false，实际进程与生成链未验 |
| `--ref <branch>` | cloud environment 的基准分支 | 缺失 |
| `--remote-control [name]` / `--rc` | 启动 Remote Control | 缺失 |
| `--remote-control-session-name-prefix` | Remote Control 自动会话名前缀 | 缺失 |
| `--restricted` | 限制工具、配置、工作目录和权限模式 | 缺失 |
| `--safe-mode` | 禁用用户自定义但保留 managed policy | 缺失 |
| `--system-prompt-snapshot on\|off` | 按会话复用或重建 system prompt | 缺失 |
| `--teammate-mode` | in-process/auto/tmux/iTerm2 teammate 展示模式 | 部分/值域未对齐 |
| `--teleport [session]` | 恢复 cloud session 到本地 | 缺失 |
| `--tmux=classic` | 传统 tmux 模式 | 部分，当前只识别布尔 flag |
| `--init`, `--init-only`, `--maintenance` | Setup hooks / SessionStart hooks 的启动阶段 | 缺失 |

### 1.3 顶层 shell 子命令

官方 2.1.329 命令：`agents`, `attach`, `auth`, `auto-mode`, `doctor`, `gateway`, `import`, `install`, `logs`, `mcp`, `plugin|plugins`, `purge`, `respawn`, `remote-control`, `rm`, `setup-token`, `stop|kill`, `ultrareview`, `update|upgrade`，以及 `daemon` 的 `logs/run/status/stop`。

当前 parser 虽列出多个名称，只有表中已明确接入的命令会进入实际 handler；其余命令仍会由 dispatch 按未实现处理：

| 命令组 | 必须实现的子命令 | 当前状态 |
|---|---|---|
| `mcp` | `add`, `add-from-claude-desktop`, `add-json`, `get`, `list`, `login`, `logout`, `remove`, `reset-project-choices`, `serve` | `add`、`add-from-claude-desktop`、`add-json`、`get`、`list`、`login`、`logout`、`remove`、`reset-project-choices` 已覆盖核心来源/行为并有真实二进制测试；`login/logout` 的 HTTP OAuth loopback fixture 覆盖 discovery、手工回调、token 持久化、撤销和幂等清理，真实第三方服务、SSE、claude.ai connector、Mac Keychain 尚未在本机验收。`add-from-claude-desktop` 实现了官方 scope 解析、macOS/WSL 路径定位（含 `%USERPROFILE%` 映射与 `/mnt/c/Users` 扫描）、`mcpServers` 读取、重名编号后缀与按 scope 导入；headless CLI 直接全量导入并回报结果，交互式多选由已有 `MCPServerDesktopImportDialog` 覆盖。Mac/WSL 真机导入未在本机验收（原生 Windows 正确返回官方不支持提示）。`serve` 已通过 5/5 真实二进制用例（初始化、真实工具调用、错误恢复、取消/EOF），stdout 仅协议；工具清单仍不等同于原版全部 22 项；`mcp list` 空列表提示已按 2.1.332 补全为 ``No MCP servers configured. Use `cometix mcp add` to add a server.``（与官方一致，二进制名替换）；`mcp get`/`mcp remove` 的缺省提示（`Run `claude mcp add` to add one.` 反引号）与 `mcp add-json` 的错误输出（无 `Error:` 前缀）亦已按 2.1.332 对齐；2.1.332 复验补充：mcp get 状态符 Connected=`√`/Failed=`×`（此前同一符号）、`Environment:` 段恒显示（此前空 env 省略）、健康检查进度用 `…`（此前 `...`）、`File modified … [project:]` 去 `//?/` 前缀——均已对齐。`mcp list` 非空渲染已对齐为 `name: <cmd args|url> - <status>[ — <error>]`（HTTP URL 已脱敏）；剩余差异仅为失败错误详情文案（客户端/传输层，官方 `CONNECTION_CLOSED: Connection closed` vs 本实现 `connection closed: initialize response`），`mcp get` 的 Issue 同理；已将常见 `connection closed: initialize response` 映射为官方 `CONNECTION_CLOSED: Connection closed`（用 `cmd /c exit` 服务器核对 add/get/list transcript 逐字节一致），其他错误变体（如缺失可执行文件的 `program not found`）文案仍可能与官方不同，标待核；`mcp --help`/裸 `mcp` 现输出 MCP 帮助（`--help`→stdout exit0，裸 `mcp`→stderr exit1），与官方 2.1.332 逐字节一致（二进制名替换）；`is_live_mcp_command` 已覆盖裸 `mcp`/`--help`/`-h`（并按 `subcommand == "mcp"` 门控，避免 `plugin init … --with … mcp` 这类参数里出现的 `mcp` 被误判成 mcp 命令而打印帮助——修复了一处派发劫持回归）；`mcp get/list/add-json --help` 文本已对齐（`⏸` 符号与换行、`add-json` 描述段与选项），全部 mcp 子命令 `--help` 与官方一致（二进制名归一后）。`mcp add-json --client-secret` 与 `mcp add --client-secret` 已按 2.1.332 实现：优先取 `MCP_CLIENT_SECRET`，否则 TTY 提示；非 TTY 且无环境变量时报 `No TTY available to prompt for client secret. Set MCP_CLIENT_SECRET env var instead.` 并在写入服务器**之前**中止（此前 `mcp add` 是静默跳过并照常写入）；仅对带 `clientId` 的远程服务器生效，其余忽略；有 secret 时写入 `.credentials.json`。`mcp add-json` 整体已对齐 2.1.332：成功消息 `Added {stdio|sse|http|ws} MCP server <name> to <scope> config`（此前为 `Added MCP server 'name' to <scope> scope.`），zod 风格校验文案（`url: expected string, received undefined`、`unknown "type". Use "stdio", "sse", "http" (or "streamable-http") or "ws".` 等，多问题逗号连接），写入形状（丢弃未知键、`args` 默认 `[]`、`streamable-http`→`http`、保留 `timeout`/`oauth{clientId,callbackPort,authServerMetadataUrl,scopes,xaa}`）；为此在共用 `mcp_server_config_schema` 的 stdio/sse/http/ws 分支补了可选 `timeout`，oauth 补了可选 `scopes`。55 个隔离场景（含存储文件内容）与官方逐一比对一致，`tests/mcp_add_json_cli.rs` 6 项真实二进制验收。`mcp add` 22 个场景（stdio/http/sse/streamable-http、`-e`/`-H` 脱敏、user/project/local scope、各类错误路径）亦与官方逐一一致；`mcp add -s project` 的 `File modified` 路径去掉 `\\?\` verbatim 前缀（此前显示 `//?/`），新增 `tests/mcp_add_cli.rs` 3 项真实二进制验收。另：`mcp add`/`remove`/`add-json` 成功消息与 `File modified … [project:]` 已按 2.1.332 逐字节对齐（remove 的 `"name"` 加引号、project 路径正斜杠规范化；`describe_mcp_config_file_path` 的 project 亦规范化为正斜杠，UI 同步） ；`mcp get` 缺参/多余参数、`mcp add-json` 缺参文案已对齐官方（缺参统一 `error: missing required argument 'name'`／`'json'`；多余位置参数忽略，取前 N 个） ；`mcp get`/`mcp list` 未知选项报 `error: unknown option`（原样，不加 `Error: `） |
| `plugin`/`plugins` | `configure`, `details`, `disable`, `enable`, `eval`, `init/new`, `install/i`, `list`, `marketplace`, `prune/autoremove`, `restore-set-aside`, `tag`, `test`, `uninstall/remove`, `update`, `validate` | 顶层 CLI 已接入 `plugin list`、`plugin enable`、`plugin disable`（含 `-a/--all`、`-s/--scope`、`--json`）。✅ **2026-11-29 已将 `plugin list` 重新对齐到 2.1.332**（文本与 `--json` 在 0 个与 2 个已安装插件场景均与官方逐字节一致）：文本含 `Built-in plugins` 段（`cc-plugin-agents-md@builtin`（hasUserConfig）/`cc-plugin-plugin-authoring@builtin`/`cc-plugin-privacy@builtin`）、每条 installed 含 `Read from: <folder>` 行、`Status` 用 `√`；`--json` 每条 installed 含 `readFromFolder`/`folderVersion`/`lastUpdated` 并追加 3 个 builtin 条目（`version`=unknown、`scope`=user）。注：内建插件 bundle 的运行时内容未移植（仅 descriptor 用于列表展示）。其余子命令已按 2.1.332 复验：enable/disable/uninstall/update/details/configure 输出与官方逐字节一致；`plugin marketplace list` 现对含空白或非 ASCII 的路径用 `“…”` 引号（已对齐，`--json` 一致；纯 ASCII 路径仍为无引号括号）；install/marketplace add 亦与官方一致。以下为对照 2.1.316 的既有结论：`list` text/`--json` 字段顺序与官方逐字节一致；`enable/disable` 复用已移植的 `set_plugin_enabled_op`/`disable_all_plugins_op`，成功 `√ …`、已启用/已禁用 `× Failed to …` 与 `--json`（含 `failureCode: already_in_goal_state`）均对齐，写回 `settings.enabledPlugins`（enable=true/disable=false）。`plugin uninstall`（`remove`）亦已接入（复用 `uninstall_plugin_op`；`--json` 含 `keptData`、支持 `--keep-data`/`-s/--scope`，成功/未找到与官方逐字节一致；`--prune` 仅回显空裁剪行，依赖裁剪逻辑待核）。其余子命令（eval/restore-set-aside/test）仍缺失；`plugin validate` 部分接入（manifest 诊断改用移植引擎 `utils::plugins::validate_plugin::validate_plugin_manifest`（errors + warnings，含 category/author 等诊断；经 `block_on_from_sync` 调用）+ README/LICENSE/ICON 目录检查 + 判定（无错无警→√ passed；仅警告→√ passed with warnings；有错→× failed）；已在合法/空名非法/带警告(category+缺 author)/含空格 4 个 fixture 上与官方 2.1.332 human 输出逐字节一致；`--json` 报告已实现（success/strict/target/manifest{file,type,errors,warnings,notes,gatingHooks,wasm,modules}/contents/provides/hosts/advice/directory{profile,findings,undecided,incomplete,failure,notes} 结构；新建插件 good/invalid/warn 三场景与官方逐字节一致）；`--strict` 亦已实现（有警告→`× Validation failed (--strict treats warnings as errors)` exit1；json strict:true、success:false；`plugin validate --help` 已换成官方完整文案含 --strict 说明）；`--profile directory` 语义已实现（blocking 问题升级为致命：human 省略 “These plugin directory checks…” 行并判定 `× Validation failed (--profile directory: the plugin directory would refuse a submission of this plugin)`；JSON directory.profile="directory"、directory.failure=该文案、success=false 但 provides/hosts 仍非 null；human+json 与官方逐字节一致）；README 字数<40（README_TRIVIAL，按 split_whitespace 计数）与 README 无安装命令时的 advice 已实现（human `i Advice (does not change the verdict):` + `  > file: message` + 6 空格 installLine；json `advice:[{file,message,installLine}]`）；图标有效性（ICON_INVALID）亦已实现（PNG 签名/尺寸 512–2048 方形/<2MB 校验，SVG 危险构造检测，未知格式视为不可用；fix 为 null，human+json 与官方逐字节一致）；含组件插件的 skills/commands/agents 已从目录扫描产出（provides.skills/commands/agents 为 `<plugin>:<name>`，hosts.unread 含 skills+commands 且 reason="process"；contents 恒为 []，与官方一致）；hooks/mcpServers/lspServers/outputStyles 的 provides 与 hosts.named（远程 mcp 记 {host,sources:[{type:"mcp",name}]}）/unread（hooks 按事件去重、stdio mcp 才进 unread）已实现，含默认目录 hooks/hooks.json、.mcp.json 探测与 manifest 声明（路径或内联对象）；连接远程 MCP 但缺 privacyPolicyUrl 时的 PRIVACY_URL_MISSING 警告亦已实现；themes/workflows/bin/monitors/modules 等其余 provides 与更细目录检查待补；另：`$schema` 键现被 strict manifest 校验接受（此前会误报 Unrecognized key）、根级 `SKILL.md` 记为 `<plugin>:<plugin>` 技能，`plugin init --with hooks mcp` 生成的插件 `validate --json` 与官方逐字节一致），`plugin install`（`i`）亦已接入（本地目录 marketplace：经 `install_plugin_op` 安装并写 installed_plugins；首次 `Installing plugin "<p>"...√ Successfully installed plugin: <id> (scope: <s>)`，已安装则 `… is already installed … loads in place from <src>`，`--json`（首次无 version 字段、已安装含 installedVersion/availableVersion）与官方逐字节一致；`--config/--accept-command/--marketplace/--registry/-y` 已解析未应用；网络源 github/url/npm 需网）。`plugin update` 亦已接入（复用 `update_plugin_op`：本地文件夹插件输出 `Checking for updates for plugin "<p>"…` + `<n> is read from its folder, <src>: nothing to update. …` + `√ <n> is already at the latest version (<v>).`；`--json` 含 `updateOutcome/oldVersion/newVersion`，与官方逐字节一致；真实版本升级（源 plugin.json 1.0.0→1.1.0）后 `update` 升到 1.1.0 并打印 `√ Plugin "<name>" updated from 1.0.0 to 1.1.0 for scope user. Restart to apply changes.`，installed_plugins/cache 版本目录亦与官方一致；并修复 update 依赖的 `node_path_join` 在 Windows 盘符后丢失根分隔符（`C:`→`C:Users`）的 bug，新增回归测试）。`plugin configure` 已接入：无 `userConfig` → `<n> (<id>) has no options to set.`（`--json` 全空）；有 `userConfig` → 人类可读 `Options for <n> (<id>):` + 每项 `> key — title (optional, set|not set)` + 尾部提示，`--json` 输出 `schema/inputs/choices/configured/unconfigured`（inputs 按类型取 stored 或默认、choices 对 boolean 为 true/false），`--values-stdin` 从 stdin JSON 保存到 `settings.pluginConfigs` 并打印 `Configuration saved. Restart CometixCode to apply it.`；与官方 2.1.332 端到端场景一致（仅产品名 CometixCode/Claude Code 不同）。`plugin install` 在插件声明了未设置 `userConfig` 时追加 `N userConfig option(s) not yet set — run /plugin configure <id> in CometixCode, or pass --config KEY=VALUE.`；`plugin install --config KEY=VALUE`（可重复）安装时即写入 settings.pluginConfigs 并参与未设置计数（此前仅解析未应用）。`plugin details` 部分接入（空清单输出逐字节一致：header / `Description` / `Source` / `Component inventory` 全 0 / `Always-on: ~0 tok`；含组件时组件清单与 `Per-component` 表逐字节一致（`Skills (1)  one`、列宽与 `< 20` 桶均一致），但 `Always-on` 合计为近似估计（官方 ~8 vs 本地 ~3，精确口径待核），其余结构一致）。`plugin marketplace list`（`--json`）已接入（文本含内置 `anthropic-plugin-directory`，JSON 仅已配置项并按 source 输出 `path`/`repo`+`installLocation`，与官方逐字节一致）；`plugin marketplace remove|rm` 亦已接入（复用 `remove_marketplace_source`，删声明/缓存/各 scope 的 extraKnownMarketplaces；成功 `√`、未找到 `× Failed to remove marketplace`、`--json` 与官方逐字节一致；内建 anthropic-plugin-directory 走"关闭"提示；`--scope` 解析但按全 scope 处理、关闭状态持久化待核）。marketplace `add` 已接入（本地目录源：经 `add_marketplace_source` 写入 known_marketplaces，并声明到 `settings.extraKnownMarketplaces`，`Adding marketplace…√ Successfully added marketplace: <name> (declared in <scope> settings)` 与 `--json` 与官方逐字节一致；`--scope` 支持 user/project/local；github/url 源需网络、`--sparse`/`--claudeai` 未验）；marketplace `update` 亦已接入（`update [name]` 经 `refresh_marketplace`：`Updating marketplace: <name>...`+`Validating local marketplace`+`√ Successfully updated marketplace: <name>`；无 name 更新全部、跳过内置目录并计数，`--json` 的 message 含进度，均与官方逐字节一致；`--json` 无 name 报错；github/url 源需网络）。`plugin tag` 亦已接入（2.1.332 复验：dry-run / 实际打 tag / `-m` 消息 / 不存在路径 `Path not found: <abs>` 4 个场景与官方一致）（读 plugin.json name/version，输出 description/version/author 警告与 Plugin/Version/Tag 块；创建注解 tag `{name}--v{version}`，默认 message `"{name} {version}"`、`-m` 支持 `%s`；`--dry-run` 打印 git 命令，`--force` 跳过 dirty/已存在检查并 `tag -f`/`push --force`，`--push`/`--remote` 已接；与官方逐字节一致。marketplace 一致性检查与 `--push` 真实网络推送未在本机验收）。`plugin prune`（`autoremove`）亦已接入（本 build 无自动安装依赖链，故恒报 `Nothing to prune (no auto-installed plugins at <scope> scope).`；支持 `--dry-run`/`-s/--scope`/`-y`，`--json` 非法）。`plugin init`（`new`）亦已接入（基础 scaffold：`.claude-plugin/plugin.json` + `SKILL.md`，`--with agents/hooks/mcp` 模板与官方逐字节一致，支持 `--force`/`--author`/`--author-email`/`--description`；`--with skills` 模板亦已对齐（生成 `skills/example/SKILL.md`）；`lsp/output-style/channel` 模板待补。另：`plugin init` 的 `~` 路径缩略改用用户主目录（此前误用配置目录，会显示成 `~/skills/<n>`）、`description` 默认 `TODO: describe what this plugin provides`、`author`/`author-email` 默认取 `git config user.name`/`user.email`——均与官方 2.1.332 一致（路径/输出/脚手架文件逐字节，3 个场景一致））。`plugin list --data-size` 已实现（`--json` 下追加 `dataDirSize:{bytes,human}`，复用 `get_plugin_data_dir_size`，与官方逐字节一致）；另修复 `plugin list` 的 enabled 误报：settings 同时含 `extraKnownMarketplaces` 与 `enabledPlugins` 时，此前经 settings 加载器会把整份文件丢掉导致 enabled=false，现改为直接读 settings 文件（user→project→local 合并）的 enabledPlugins；`plugin list --data-size` human/json 复验与官方逐字节一致；`plugin list --json --available` 亦已实现（输出 `{installed,available}` 信封，available 依各 marketplace 目录列举 `pluginId/name/description/marketplaceName/source`，与官方逐字节一致；本地目录 marketplace 可验，网络源需其缓存）；`disable --all` 官方计数语义待核。裸 `plugin` 与裸 `plugin marketplace` 现输出帮助到 stderr 并 exit 1（`--help`/`-h` 仍 stdout exit 0），与官方 2.1.332 行为一致；各子命令 `--help` 文本因 cometix/CometixCode 命名与官方存在名称差异（结构一致），个别选项文案已按 2.1.332 对齐：`purge --all` → `Delete data for every project (can't be used with [path])`、`-i` → `Ask before deleting each item`；`plugin install --help` 全文对齐（含更完整的 --accept-command/--config/--json/--marketplace/-y 说明，且不再列出 `--registry`）；`plugin update --help` 全文对齐（--accept-command 完整说明、-s default auto-detect、-y 完整说明）；`plugin uninstall/prune --help` 的 `-y` 文案改为 "required when input or output is piped or redirected"。交互 UI/loader 已存在 ；`plugin --help` 命令表与列宽已与官方整表对齐（含 eval/restore-set-aside 列项、init/install/update/tag/validate 说明） ；`plugin details` 未安装改为官方文案并输出到 **stdout**；`plugin validate` 对不存在路径打印 `File not found` 后**跳过目录检查段**直接给判定 ；`plugin install/update/uninstall --json` 失败时输出与官方一致（install/update 失败 JSON 字段 `command,outcome:"failed",plugin[,pluginId],scope?,message,failureCode:"not_found"/"not_installed"`，uninstall 补 `scope` 与 `failureCode`；human 错误仍走 stderr） ；修复 settings 同时含 `extraKnownMarketplaces` 时 enable/disable/update/uninstall 误判 enabled（新增 `settings::get_enabled_plugins_raw` 直读文件，plugin_operations 与 plugin_startup_check 的 enabled 判定全部改用；成功路径 list/details/disable/enable/update/marketplace list/uninstall 的 `--json` transcript 与官方逐字节一致） ；`plugin marketplace update`（全部）在内置目录跳过提示后，若无可更新项输出官方文案 `No marketplaces needed updating`（此前误用 `√ Successfully updated 0 marketplaces`）；本地目录 marketplace 的 add/list/update(human+json) transcript 与官方逐字节一致 ；`plugin list --available --json` 现已排除已安装插件（available 语义=未安装），市场含未安装/已安装插件的 transcript 与官方一致 ；`plugin list --json` 的 `projectEnabled` 现按 project 作用域 settings（`.claude/settings.json` enabledPlugins）计算（此前恒 false）；enabled/disabled/projenabled 三状态 human+json 均与官方一致 ；`plugin install` 现按官方自动安装 `plugin.json` 中声明的 `dependencies`（安装前把源 manifest 的 deps 合并进 marketplace entry 供 dependency_resolver 解析），成功消息追加 `(+ N dependency(ies): name,…)`（裸名）；parent+child fixture transcript 与官方逐字节一致 ；`plugin uninstall` 卸载被依赖插件时追加官方 `— warning: required by <name>`（反向依赖改由扫描已安装插件磁盘 manifest 的 dependencies 计算，因 loader manifest 可能缺 deps）；随后 `plugin prune` 清理孤立依赖——依赖场景 uninstall/prune/list transcript 与官方逐字节一致 ；`plugin disable` 对仍被启用的插件依赖（如 disable child 而 parent 依赖它）按官方**拒绝**并提示 `<name> is still required by <dep>. Disable that plugin first, or disable everything together: cometix plugin disable <dep> && cometix plugin disable <name>`（反向依赖同样由磁盘 manifest 扫描补齐）；依赖场景 disable/update transcript 与官方逐字节一致 ；`plugin disable --all` 现一次性禁用所有启用的插件（含 3 个内置 @builtin，输出 √ Disabled N plugins）并绕过反向依赖阻塞；`plugin enable --all` 按官方报 unknown option '--all'（仅 disable 接受 --all）；依赖场景 disable/enable --all + list transcript 与官方逐字节一致 ；自动安装的依赖在 installed_plugins.json 标记 `auto: true`；`plugin uninstall` 后若产生孤立自动依赖，stdout 追加官方 `N auto-installed dependency(ies) no longer needed: <names>. Run \`cometix plugin prune\` to remove.`；`plugin prune` 现真实检测 auto 依赖：非 `-y` 非 TTY 列出 `N auto-installed plugin(s) no longer needed at <scope> scope:` + 明细 + `Not a TTY — run \`cometix plugin prune -y\` to remove.`，`-y` 移除并输出 `Removed N auto-installed plugin(s): <names>`（依赖安装→卸载→prune→prune -y→list 全流程 transcript 与官方逐字节一致） |
| `auth` | `login`, `logout`, `status` | 本地 shell 已接入：`status` 的 JSON/文本、凭据来源、`--settings` 和退出码通过；`logout` 只执行本地凭据删除，离线输出原版“服务端撤销未确认”及 `revokeUrl`，不发起真实撤销；`login` 只完成帮助、参数互斥与关闭门禁文案，真实浏览器 OAuth/token 写入未执行。`auth_cli` 11/11，原版隔离场景 57/57 的 stdout/stderr/退出码一致；首次运行文件副作用和完整 gateway/hybrid 字段仍有差异 |
| `agents` | `--json`, `--all`, `--cwd`、派发默认参数 | 顶层 shell 已接入：`agents --json`（含 `--all`/`--cwd`）输出活动会话 JSON 数组，本 build 无后台会话故为 `[]`（与官方一致）；非 `--json` 在非 TTY 下输出官方等同提示（`requires an interactive terminal (output is piped or redirected) — use … --json for a machine-readable list`，二进制名替换为 cometix）并 exit 1；`--help`、参数值消费对齐。真实后台会话管理（supervisor/attach/stop/agent view 交互）未实现 ；`agents --help` 文案（含 `--plugin-dir`/`--restricted`/`--setting-sources` 等全部选项与列宽）已与官方整表对齐 |
| `auto-mode` | `config`, `critique`, `defaults`, `reset` | 已实现：`defaults` 与冻结原版规则逐字节一致（allow 16 / soft_deny 72 / hard_deny 1 / environment 21），`--label` 过滤一致；`config` 只合并 user/flag/policy 来源，支持 `$defaults`、空数组和 `--settings`，与原版逐字节一致；`reset` 只删除 `autoMode`，确认、`-y`、非法 JSON 边界通过。真实二进制 8/8。已知差异：多顶层键文件的 reset 键顺序不同，JSON 语义一致；`critique` 仅验证无自定义规则时不调用模型，真实模型 side query 未验 |
| `doctor` | 安装、settings、Remote Control、OTel 只读诊断 | 顶层 CLI 已接入：复用 `utils/doctor_diagnostic` 与交互 `/doctor` 共享的数据模型，打印安装类型/版本/平台/路径/搜索/自动更新/问题清单文本报告，有真实二进制测试。远程策略、OTel、安装修复等需网络或副作用的项目未覆盖 |
| `gateway` | `--config` 企业 gateway 进程 | 缺失（`--help` 文案已与官方对齐；执行需企业服务端） |
| `import` | `codex/gemini/cursor`, `--dry-run`, `--yes` | 已实现（仅 2.1.332 未开放契约）：`--help`、unavailable 文案、未知选项与 `--` 边界和原版一致，真实二进制 5/5，17/17 命令对比一致，不写 settings。原版 2.1.332 同样不执行导入，因此没有可对齐的导入行为；不宣称集成已可用 |
| `install` | `stable/latest/version`, `--force` | 缺失（`--help` 文案已与官方对齐；执行需下载原生构建） |
| `purge` | 项目数据清理、`--dry-run/-y/-i/--all` | 已实现：删除项目 transcripts/memory 目录与 `~/.claude.json` 的 `projects[path]` 条目；支持 `[path]`（默认 cwd git root）、`--all`（整 projects 目录+全部条目）、`--dry-run`、`-y/--yes`、`-i/--interactive` 及无 `-y` 时的单次确认/`Aborted.`。输出 envelope、item 计数、错误文案（unknown option / too many arguments / `Cannot specify both a path and --all.` / no-state）与原版逐字节一致。8 项真实二进制验收 + 5 项单元测试。file-history 与 tasks 目录实测原版也未删除，按实测行为对齐。另：`purge` 无 path 且非 `--all` 时按官方在非 TTY 直接报 can't-read-keyboard 错误（即使 `--dry-run/-y/-i`）；给出 path 或 `--all` 则不需要键盘（输出 `No Claude Code project data found …`），8 个变体逐字节一致。2.1.332 复验：空态提示为 `No Claude Code project data found for <path> under <cfg>.`（data，非 state）已对齐 |
| `remote-control`/`rc` | server mode、命名、恢复 | 缺失（`--help` 文案已与官方逐字节对齐，含 DESCRIPTION/NOTES；执行需订阅账户与常驻 server） |
| `respawn` | 指定 session 或 `--all` | 缺失（`--help` 文案已对齐；执行需后台 supervisor，缺参 `usage:` 错误亦对齐） |
| `attach/logs/stop/kill/rm` | 后台 session 生命周期 | 缺失（`--help` 文案已对齐；执行需后台 supervisor，缺参 usage 错误亦对齐） |
| `setup-token` | 长期 OAuth token 输出 | 缺失（`--help` 文案已与官方对齐；执行需订阅账户 OAuth） |
| `ultrareview` | cloud multi-agent review、`--json/--post/--timeout` | 入口存在但被 `ultrareview_enabled() -> false` 隐藏；顶层 `--help` 文案已对齐，执行需云端 |
| `daemon` | supervisor `logs/run/status/stop` | 缺失（`--help` 文案已与官方逐字节对齐；执行需 supervisor 生命周期） |

## 二、会话、后台、worktree、cloud

| 能力 | 当前状态 | 主要缺口 |
|---|---|---|
| session id / named session | 部分 | `--name` 已接入并有应用单测；跨项目搜索、运行中 resume/attach 与完整显示名恢复链尚未验收 |
| fork / branch / rewind | 部分 | `commands/fork` 是 generated-stub，checkpoint 与文件回滚链未完整 |
| background session | 缺失 | supervisor、socket、worker、日志、attach、stop、rm、respawn、恢复 |
| agent view | 部分 | in-process UI 有，shell `claude agents --json`、跨 session 管理未闭环 |
| git worktree | 部分 | Enter/ExitWorktree 工具存在，但 CLI `-w`、命名/PR/MR 基准、清理和 hooks 未闭环 |
| tmux/iTerm2 panes | 缺失 | `--tmux`, `--tmux=classic`, teammate display backend |
| cloud session | 缺失 | cloud create/follow-up/environment/metadata/ref |
| teleport | 缺失 | cloud session picker、branch fetch、transcript attach |
| Remote Control | 缺失 | bridge transport、entitlement、server mode、resume after stop |
| Desktop handoff | 部分 | 只有 slash 命令/UI 投影，缺 Desktop 协议 |

代码证据：`src/tasks/remote_agent_task.rs`、`src/utils/feature_flags.rs` 的 Bridge/RemoteControl、`src/tools/exit_worktree_tool/mod.rs`、`src/cli/config.rs`。

## 三、内置 slash commands / bundled skills / workflows

当前 `src/commands/mod.rs` 有本地命令目录和动态 skill/plugin/MCP prompt 合并，属于基础设施已实现；但官方 2.1.329 的 bundled skills、workflows 仍缺很多。

### 3.1 已有但需要行为回归

`/add-dir`, `/agents`, `/btw`, `/chrome`, `/clear`, `/color`, `/compact`, `/config`, `/context`, `/copy`, `/cost`, `/diff`, `/doctor`, `/effort`, `/exit`, `/fast`, `/help`, `/ide`, `/init`, `/keybindings`, `/login`, `/logout`, `/mcp`, `/memory`, `/model`, `/output-style`, `/permissions`, `/plan`, `/plugin`, `/reload-plugins`, `/rename`, `/resume`, `/skills`, `/stats`, `/status`, `/statusline`, `/tasks`, `/terminal-setup`, `/theme`, `/usage`, `/vim`、`/voice` 等存在不同程度实现；其中 `/vim` 在官方已移除，不能简单按旧版本对齐。

### 3.2 官方有、当前缺失或只有占位的 bundled skill/workflow

`/advisor`, `/artifact-capabilities`, `/artifact-diagramming`, `/artifacts`, `/auto-mode-setup`, `/autocompact`, `/autofix-pr`, `/background`, `/batch`, `/code-review`, `/dataviz`, `/deep-research`, `/design`, `/design-login`, `/design-sync`, `/doctor prompt-audit`, `/goal`, `/loop`, `/run`, `/run-skill-generator`, `/schedule`, `/security-review`, `/simplify`, `/slides`, `/skill-doctor`, `/subtask`, `/team-onboarding`, `/teleport`, `/tui`, `/update-config`, `/verify`, `/web-setup`, `/workflow-authoring`, `/workflows` 以及新版 artifact/design/API/plugin-authoring 技能。

当前明确证据：

- `src/utils/feature_flags.rs:419`：MCP skill producer 缺失。
- `src/utils/feature_flags.rs:551`：Workflow tool not ported。
- `src/utils/feature_flags.rs:424`：Experimental skill search unavailable。
- `src/tasks/local_workflow_task.rs`、`src/tasks/monitor_mcp_task.rs`：generated-stub/no-source。
- `src/commands/mod.rs` 的 `ultrareview_enabled()`、`extra_usage_enabled()`、`thinkback_enabled()` 直接返回 `false`。

## 四、MCP

### 4.1 Runtime 已有但必须继续做一比一复核

stdio、SSE、streamable HTTP、WebSocket、OAuth、elicitation、MCP resources/prompts/tools、动态工具池、权限 prompt bridge、managed MCP、allow/deny schema 均已有代码；但需覆盖连接超时、重连、server message、pending approval、OAuth 410、资源/附件、工具列表变化和失败恢复。

### 4.2 缺失

- 顶层 `mcp serve` 已通过真实二进制 5/5：初始化、真实工具 schema、Read→Edit→Write→磁盘回读、未知工具/非法输入后 ping、取消并回收 shell、EOF 回收 shell；stdout 仅协议。`add`、`add-from-claude-desktop`、`get`、`list`、`login`、`logout`、`remove`、`reset-project-choices`、`add-json` 已接入并有真实二进制测试。`get/list/login/logout` 当前对 plugin/managed/claude.ai/dynamic 来源仍需按官方 scope 再核，不能据核心来源测试宣称完全对齐。
- MCP resources 转 skill/command 的 producer（当前 feature flag 读取不到真实 MCP skills）。
- MCP server 登录退出已接入标准 OAuth CLI 路径，HTTP loopback fixture 已验证；真实第三方兼容、SSE、connector、XAA、plugin/managed/claude.ai 来源与企业设置边界仍需继续对照。
- `add-from-claude-desktop` 已接入 scope/平台检测/路径定位/重名后缀逻辑；Mac/WSL 真机 Desktop config 导入尚未在本机验收（原生 Windows 只验证了不支持提示）。
- claude.ai connector OAuth 的完整 CLI flow，以及标准 OAuth 的更多服务端边界（动态注册、OAuth 410、跨平台密钥链）。
- MCP server `serve` 的 stdin/stdout server mode 已通过 5 个真实二进制用例；工具清单暂不等同于原版全部 22 项，依赖交互界面的工具不向 MCP host 广告。
- `mcp_auth_tool` 对 stdio 认证仍是 `Unsupported`，需与官方认证范围明确分支。

代码证据：`src/commands/mcp.rs`、`src/services/mcp/client.rs`、`src/services/mcp/use_manage_mcp_connections.rs`、`src/utils/feature_flags.rs:419`、`src/tools/mcp_auth_tool/mod.rs`。

## 五、插件、marketplace、skills

插件 manifest、marketplace、依赖、命令/skill/hook 加载和交互 UI 已有较多实现；但是官方 shell 管理面全部未接入，且部分 hook/refresh 行为仍是占位：

- CLI 全部 plugin 子命令：`configure/details/disable/enable/eval/init/install/list/marketplace/prune/restore-set-aside/tag/test/uninstall/update/validate`。
- marketplace source 类型、strict allowlist、blocked marketplace、自动更新状态。
- plugin URL/zip session-only loading。
- plugin dependency resolve/prune/restore-set-aside。
- plugin eval、test、tag、validate。
- `reload-plugins --force` 的 MCP prompt-cache invalidation 和 settings sync。
- plugin prompt hook 当前 `unsupported`。
- plugin channel/mods/Code Mode 尚未接入。

代码证据：`src/services/plugins/*`、`src/commands/plugin/*`、`src/commands/reload_plugins/*`、`src/utils/plugins/load_plugin_hooks.rs:568`。

## 六、Hooks、settings、权限与 sandbox

### 6.1 Hooks

Hook event enum 已覆盖 `SessionStart/Setup/SessionEnd/UserPromptSubmit/PreToolUse/PostToolUse/PostToolUseFailure/PermissionRequest/PermissionDenied/Notification/Elicitation/ElicitationResult/CwdChanged/FileChanged/WorktreeCreate/WorktreeRemove/SubagentStart/SubagentStop/Stop/StopFailure/PreCompact/PostCompact/TaskCreated/TaskCompleted/TeammateIdle/InstructionsLoaded/ConfigChange`。

未闭环项：

- async hook registry 的 shell wrapper/sessionEnvironment。
- HTTP/callback/background hook 的完整执行和超时。
- managed hooks only、managed failure warning、trust dialog 来源提示。
- `DirectoryAdded` 等新版事件与实际调用点。
- `PostToolBatch`、Code Mode hook failure policy。
- file watcher 的 cwd env 清理。
- plugin settings sync、hook reload 和事件 stream 输出。

代码证据：`src/services/hooks/*`、`src/utils/hooks/async_hook_registry.rs`、`src/utils/hooks/file_changed_watcher.rs`、`src/commands/reload_plugins/reload_plugins.rs`。

### 6.2 官方设置参考中当前缺失的设置族

官方 `settings-reference.md` 当前列出约 249 个条目；当前 Rust `SettingsJson` 只有约 91 个顶层字段。缺失重点：

- 模型：`availableModelsMatch`, `deniedModels`, `enforceAvailableModels`, `maxEffortLevel`, `modelPicker`, `modelPricing`, `modelSettings`, `promptCacheTtl`, `subagentPromptCacheTtl`, `switchModelsOnFlag`。
- 权限：`permissions.blockReadsOutsideWorkingDirectories`, `blockWritesOutsideWorkingDirectories`, `denyInsteadOfPrompting`, `autoMode.classifyAllShell`。
- Sandbox：filesystem/network/credentials/Unix socket/Mach lookup/allowed domains/denied domains/managed domains/HTTP proxy/SOCKS proxy/TLS terminate 等完整字段。
- 内存/上下文：`autoCompactEnabled`, `autoCompactWindow`, `bashOutputMaxChars`, `fileCheckpointingEnabled`, `idleCompaction`, `skillListingBudgetFraction`, `skillListingMaxDescChars`, `taskOutputMaxChars`。
- TUI/输入：`axScreenReader`, `editorMode`, `emojiCompletionEnabled`, `maxProseWidth`, `showTurnDuration`, `spellcheck`, `terminalProgressBarEnabled`, `theme`, `timeFormat`, `timeZone`, `tui`, `viewMode`, `vimInsertModeRemaps`, `wheelScrollAccelerationEnabled`。
- 插件/技能：`disableBundledSkills`, `disableSkillShellExecution`, `skillOverrides`, `syncClaudeAiSkills`, `syncClaudeAiPlugins`, `disableCommandPluginSources`, `pluginSuggestionMarketplaces`, `prependPlugins`, `appendPlugins`，以及 strict customization 的完整嵌套策略。
- MCP：`allowAllClaudeAiMcps`, `allowClaudeInChromeWithManagedMcp`, `disableClaudeAiConnectors`, `managedMcpServers`。
- agent/session：`crossSessionInbound`, `disableAgentView`, `isolatePeerMachines`, `processWrapper`, `teammateMode`, `worktree.baseRef/bgIsolation/location`。
- remote/desktop/通知：`agentPushNotifEnabled`, `awaySummaryEnabled`, `disableArtifact`, `disableDesktopLocalSessions`, `disableRemoteControl`, `enableArtifact`, `inputNeededNotifEnabled`, `preferredNotifChannel`, `remoteControlAtStartup`, `sshConfigs`, `sshHostAllowlist`, `sshHostCommands`。
- auth/provider：`allowedProviders`, `forceLoginGatewayUrl`, `gatewayInternalNetworks`。
- enterprise：`disableSideloadFlags`, `forceRemoteSettingsRefresh`, `managedSourcesBehavior`, `parentSettingsBehavior`, `policyHelper`。
- tools/telemetry/global config：browser/mobile simulator、feedback drafts、desktop cleanup、autoConnectIde、autoInstallIdeExtension、copy behavior、default agent view、diff tool、left arrow agent view、team default model 等。

## 七、Tools / Agents / Tasks / Teams

主工具注册表较宽，但以下功能仍不能标为一比一完成：

- `SleepTool` 未注册：`src/tools/sleep_tool/mod.rs` 明确 TODO。
- `tool_execution.rs:9618` 仍有 registered safe-stub tools，需要逐个拆出名称和真实执行契约。
- Skill message loop、tool override、fork subagent runtime 尚有未 port 说明。
- remote agent task 的 spawn/poll/restore/archive/sidecar/notification 缺失。
- auto-dream fork/onMessage/pill/dialog 缺失。
- workflow/monitor task 为 generated stub。
- teammate routing 的 cron/background 仍 deferred，孤儿任务会被丢弃。
- cross-session UDS/bridge peer addressing 缺失。
- agent team 的 tmux/iTerm2/remote display、permission relay、plan approval、stop/idle 完整状态机需回归。

## 八、Compaction、memory、API/provider

- `context_collapse` store-backed collapse/recovery 是 no-op。
- `reactive_compact`、`snip_projection` 是 generated-stub safe no-op。
- agent memory snapshot 只记录 `pendingSnapshotUpdate`，缺 SnapshotUpdateDialog。
- `/clear` 的 prompt cache break、日期 emit、session ingress 清理未 port。
- `verifyApiKey` 仍为 stub。
- API error 分类、401/403 OAuth 恢复、provider fallback、fast-mode cooldown、subscriber/entitlement 判断仍有 TODO。
- Bedrock/Vertex/Foundry 可配置但第三方 provider 的全部认证、模型、错误、auto mode 和 gateway 行为未完成一比一复核。

## 九、IDE、Chrome、voice、desktop、artifact、channels

- IDE：JetBrains 环境变量和连接链路只有半实现；VS Code/IDE diff、accept、file links、terminal integration 不在当前 CLI 中闭环。
- Chrome：只有启动开关/UI，缺浏览器扩展连接、页面操作、console、审批、computer-use 真实链路。
- Voice：feature gate 存在，runtime voice streaming 未实现。
- Desktop：handoff/desktop session/cleanup/parallel panes/preview 缺失。
- Artifacts/design/slides：当前没有 artifact backend、Design、Slides 和下载/发布链。
- Channels：channel notifications、allowlist、permission relay、managed plugin channels 默认关闭或缺 transport。

## 十、2.1.329 近期变更必须纳入回归

从官方 changelog 对照，至少要补以下新版回归：

- 2.1.329：hooks trust 来源提示、managed hook load warning、`/tasks` 汇总 scheduled tasks/loop/goal/forks、MCP server message、marketplace auto-update status、Code Mode hooks/telemetry、scheduled task resume/stop 语义。
- 2.1.328：MCP hook `onFailure=block`、auto mode 第三方 provider、managed mods、OTel endpoint warning、deferred tool resume、self-hosted metadata/hook label、Code Mode 和 background task 语义。
- 2.1.327：`mcp add-json <name> -` stdin 导入（本仓库已实现）。
- 2.1.321 及之后：background agent view、Remote Control、cloud/teleport、plugin eval、workflow、artifact/design、prompt suggestion、restricted/safe mode 等能力必须按版本记录，不得只看最近一条 changelog。

## 十一、实现顺序与提交门槛

按依赖和可本地验收程度排序：

1. CLI parser/help/dispatch：先补新参数的严格解析、值域和错误边界，避免 typo 被 `starts_with` 静默接受。
2. MCP shell 子命令：已完成 `list/get/remove/add/login/logout/reset-project-choices/add-json/add-from-claude-desktop` 与 `serve` 5/5；每个命令独立测试和提交。
3. Auth/install/import/purge 等本地无云依赖命令（`doctor`、`auto-mode`、`import` 未开放契约、`auth status/logout` 已完成；`auth login` 真实 OAuth、`install/update`、`purge` 仍缺）。
4. Plugin shell 管理面和 marketplace 本地操作。
5. session-id/fork/name、worktree/tmux、background supervisor/agent view。
6. hooks/structured stream、settings schema、permission/sandbox 完整字段。
7. bundled skills/workflows/scheduled tasks/goal/channels。
8. cloud/Remote Control/teleport/Desktop/IDE/Chrome/artifacts 等外部服务链。

每个功能必须形成：

1. 失败或未实现的稳定回归用例。
2. 最小实现。
3. 定向测试、相关回归和构建记录。
4. 通过后独立中文 Git 提交并推送到 `fork/master`。
5. 回写本文件状态、测试命令、提交号和未覆盖边界。

因此，本文件是当前“全部缺失内容”的基线清单；后续任何“已完成”都必须以这里的条目和测试证据为准。


### 11.9 CLI `--help` 全量审计（2026-12-07）
- `auto-mode` 首参为选项（如 `auto-mode --json`）时报 `error: unknown option '--json'`（此前误报 unknown command）；其余 `config/reset/critique/help` 及 `--json` 变体与官方一致。
- 修复非交互校验回归：无 prompt/非 TTY 的 `Input must be provided …` 检查移回所有子命令/print 处理之后，避免抢先拦截 `auth status/logout/login --help`、`mcp`、`plugin` 等（该错误仍对 bare 与 `--no-session-persistence` 无 prompt 情形生效，后者在 no-session 分支内单独判定）。auth 各变体与官方一致。
- `--input-format stream-json` 本地行处理对齐：非法 JSON 行报 `Error parsing streaming input line (type=unknown, N chars): SyntaxError`（N 为字符数）；纯空白行（含空格/制表/`\r`，LF 或 CRLF）在 2.1.332 静默跳过、不再报错；空 stdin 正常退出（exit0）。
- headless 输出格式细分：`-p --output-format json/stream-json` 未登录时输出结构化 `result` 记录（`type:"result", is_error:true, subtype:"success", terminal_reason:"api_error", result:"Not logged in · Please run /login"` 等官方字段，动态字段归一后一致）；`-p --output-format stream-json` 无 `--verbose` 报 `Error: When using --print, --output-format=stream-json requires --verbose`。
- headless 未登录对齐：`-p`（或 argv/stdin 提供 prompt）在无凭据时，按官方先输出 stdout `Not logged in · Please run /login` 并 exit 1，不再发起 API 请求报 `cannot retry: Could not resolve authentication method…`。
- print 模式参数组合校验顺序/文案对齐：`--input-format=stream-json` 与 `--include-partial-messages` 报错补句号；带 `--permission-prompt-tool`/`--permission-prompts host` 且无 prompt/`-p` 输入时由“Input must be provided …”优先（官方顺序）；`--no-session-persistence`（无 prompt、非 TTY）也先报输入错误。5 组组合 transcript 逐字节一致。
- 非交互启动对齐：piped stdin 且无 prompt/`-p` 时（含 bare 与 `-p`），按官方输出 `Error: Input must be provided either through stdin or as a prompt argument when using --print`（stderr，exit1），不再误启 TUI；print 的 debug 日志汇不再硬编码 stderr，仅 `--debug-to-stderr`/配置时输出（消除多余 `[DEBUG]` 噪声）。
- 产品版本统一为 `2.1.332`（Cargo.toml 版本 0.2.0→2.1.332）：`--version`、doctor 版本（改用 `env!("CARGO_PKG_VERSION")`）、欢迎横幅、会话记录版本等处均与官方一致。
- 值校验对齐：`--thinking`∈{enabled,adaptive,disabled}、`--max-thinking-tokens`/`--max-turns` 必须为数字（否则官方文案 `... must be a number`）；`--effort` 非法值按官方打印 `Warning: Unknown --effort value '<v>' — ignoring it and using the default effort. Valid values: low, medium, high, xhigh, max.`（**stderr、仅一次**，故从 validate_values 移到 dispatch 打印，避免重复调用时双打印）。10 组值校验 transcript 逐字节一致。
- 顶层选项本地解析对齐：`--version`/`-v` 输出 `2.1.332 (CometixCode)`（新增 `product::PARITY_VERSION`）；未知顶层选项报 `error: unknown option '<flag>'`（原为 `Unimplemented:`）；`--output-format` 非法值报 `error: option '--output-format <format>' argument '<v>' is invalid. Allowed choices are text, json, stream-json.`，`--permission-mode` 非法值报 `... Allowed choices are acceptEdits, auto, bypassPermissions, manual, dontAsk, plan.`（均在 dispatch 前 validate_values 硬失败，即使带 --version）。12 组顶层选项 transcript 逐字节一致。
- 顶层 `--help` 现改为官方 313 行 commander 帮助（`Usage: cometix [options] [command] [prompt]`，含 --agent/--agents/--append-system-prompt 等完整选项），产品名本地化（CometixCode/cometix/.cometix）后与官方逐字节一致。

对 50 个命令/子命令的 `--help` 与官方 2.1.332 做**对称归一**比较（把 `CometixCode`/`Claude Code`、`Cometix`/`Claude`、`cometix`/`claude`、`.claude`/`.cometix`、`claude.ai`/`cometix.ai` 折叠为同一记号）：**0 处结构性差异**。即本地 `--help` 文案与官方结构完全一致，仅产品名/路径记号不同（预期差异）。

覆盖：`mcp` 全套（add/add-json/get/list/remove/reset-project-choices/login/logout/serve/add-from-claude-desktop）、`auth`/`doctor`/`auto-mode`/`import`/`purge`/`agents`、`plugin` 全套（含 `marketplace` 子命令）、`install`/`update`/`upgrade`/`gateway`/`setup-token`/`attach`/`logs`/`stop`/`kill`/`rm`/`respawn`/`ultrareview`/`daemon`/`remote-control`/`rc`。
