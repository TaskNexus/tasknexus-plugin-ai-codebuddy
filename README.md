# tasknexus-plugin-ai-codebuddy

TaskNexus AI 底座插件（`ai` 2.x）的腾讯 CodeBuddy Code（WorkBuddy Code，npm 包 `@tencent-ai/codebuddy-code`）厂商插件。纯后端，没有前端工程，也没有数据库迁移。

- 插件 ID：`ai_codebuddy`
- 服务名：`ai.provider.codebuddy`（底座通过 `list_services("ai.provider.")` 发现）
- 契约：底座仓库 `docs/RUNTIME_CONTRACT.md` 第 1 节
- 实测版本：@tencent-ai/codebuddy-code 2.190.0（未登录，只录到失败路径，见 `backend/tasknexus_ai_codebuddy/fixtures/README.md`）
- 图标：`icon-[ri--robot-2-line]`（Remix Icon 没有 CodeBuddy 图标）

本插件只负责把一次运行请求翻译成命令行、把 CLI 的 stdout 翻译成底座事件；进程的启动、`cwd`、`HOME`、环境变量、超时与取消都由底座 / Runner 处理。

## 命令

```text
codebuddy -p --output-format stream-json --include-partial-messages \
          [--model <模型>] [--resume <会话 ID>] [--dangerously-skip-permissions] [全局 extra_args...]
```

- prompt 通过 **stdin** 传入（`-p` 不带 prompt 参数时从 stdin 读取，已实测），因此以 `-` 开头的 prompt 和超长 prompt 都安全。
- `stream-json` 不需要 `--verbose`（已实测）；`--include-partial-messages` 让正文和思考按增量输出。
- `--model` 只在请求带模型时传入，取值是模型 ID，如 `default-model`、`fast-model`、`balanced-model`、`primary-model`、`deep-model`，或 `codebuddy --help` 中列出的具体模型。可用模型取决于账号版本。
- 版本检测：`codebuddy --version`（输出 `2.190.0`）。

CodeBuddy 的 stream-json 与 Claude Code 对齐，事件映射：

| CLI 输出 | 底座事件 |
| :-- | :-- |
| `system` / `init` 的 `session_id` | `session` |
| `stream_event` → `content_block_delta` → `text_delta` | `delta` |
| `stream_event` → `content_block_delta` → `thinking_delta` | `thought` |
| `assistant` 帧里的 `tool_use` | `tool_call` |
| `user` 帧里的 `tool_result` | `tool_result` |
| `result` 的 `result` 字段 | `message` |
| `result._meta["codebuddy.ai/turnUsage"].total.usage`、`duration_ms` | `usage` |
| `result` 且 `is_error=true` 或 `subtype=error_*` | `error`（取 `errors` 列表，没有时取 `result`） |

与 Claude Code 的差异：

- **出错时退出码仍为 0**（实测未登录）。CLI 先输出一条正文为错误文本的 `assistant` 帧，再输出 `is_error=true` 的 `result`。这种 CLI 自己生成的帧没有 `_messageId`，本插件先暂存它的文本：紧接着的 `result` 报告同一个错误时丢弃，否则在下一条内容行到来时（或 `finalize` 时）按原顺序作为 `delta` 输出。
- CodeBuddy 把每个历史条目单独输出成一帧（思考、正文、`tool_use` 各一条 `assistant` 帧），同一次模型调用的帧共用 `message.id` / `_messageId`，与 `stream_event` 的 `_messageId` 相同；已经流式输出过的消息，完整帧里的正文 / 思考不再发一次。子 Agent（带 `parent_tool_use_id`）的正文不混入主回复。
- `result.usage` 是**整个会话的累计用量**，本插件取 `turnUsage.total.usage`（本轮），老版本没有 `turnUsage` 时才用 `result.usage`。
- `usage.input_tokens` 来自模型的 `prompt_tokens`，**已包含缓存命中**（CLI 源码中用它直接计算上下文占用），所以底座的 `input_tokens` 直接取它，`cache_read_tokens` 取 `cache_read_input_tokens`；若某个模型上报的 `input_tokens` 小于缓存读写之和（Anthropic 口径），则把缓存加回去。
- CodeBuddy 按 credits 计费，`total_cost_usd` 恒为 0，本插件只在它大于 0 时上报 `cost_usd`；credits 不在契约中，未上报。
- `system/status`、`system/usage_update`、`system/task_*` 等附加事件不产生底座事件。

## 续聊

`supports_native_session = true`。首轮从 `system/init` 取 `session_id`，续聊时传 `--resume <session_id>`（已实测：续聊时 CLI 报告同一个 `session_id`，新一轮追加到同一个会话文件）。不使用 `-c/--continue`（只能续最近一次，并发会串）。

会话保存在 `<home_dir>/.codebuddy/projects/<cwd 转义>/<session_id>.jsonl`，按 `cwd` 区分，所以续聊必须使用首轮相同的工作目录和 `HOME`；底座在首轮后锁定二者。按文档，`--resume` 指定的会话不存在时 CLI 报错（未实测退出码；若退出码非 0，stderr 末尾作为 `error` 返回）。

## 选项与危险选项

| 选项 | 类型 | 默认 | 说明 |
| :-- | :-- | :-- | :-- |
| `skip_permissions` | bool | `false` | 对应 `--dangerously-skip-permissions`（即 `-y`） |

- 关闭（默认）：非交互模式无法弹出确认，需要授权的操作（写文件、执行命令、网络请求）会被直接拒绝，只读工具可用。
- 开启：**危险**。Agent 不经确认执行命令、修改文件；CLI 仍会拒绝它判定为 HIGH / CRITICAL 的操作。官方文档的“完全放行”还需要进程环境 `CODEBUDDY_IS_SANDBOX=1`，本插件不设置它，需要时在全局 Agent 的 `env` 中自行添加。危险值只能在全局配置中设置，项目级无法设置任何选项。

需要更细的权限控制时，用全局 `extra_args`，例如 `["--permission-mode", "acceptEdits"]`（只自动接受文件编辑）、`["--allowedTools", "Read,Grep,Glob"]`、`["--max-turns", "30"]`。

## 凭证

`secret_env_keys`（项目级允许覆写的密钥）：`CODEBUDDY_API_KEY`、`CODEBUDDY_AUTH_TOKEN`、`CODEBUDDY_BASE_URL`、`CODEBUDDY_INTERNET_ENVIRONMENT`。

- 推荐 API Key：国际版在 <https://www.codebuddy.ai/profile/keys> 创建，中国版在 <https://copilot.tencent.com/profile/> 创建，写入 Agent 的 `secret_env.CODEBUDDY_API_KEY`。文档说明 `-p` 模式总是使用该 Key。
- `CODEBUDDY_INTERNET_ENVIRONMENT` 必须与 Key 的版本一致：国际版不设置，中国版 `internal`，iOA 版 `ioa`，专属版 `cloudhosted`，私有部署 `selfhosted`（后两者还要在 `<home_dir>/.codebuddy/settings.json` 写 `endpoint`）。它本身不是密钥，放进 `secret_env_keys` 是为了让项目级覆写 Key 时能同时切换版本。
- `CODEBUDDY_AUTH_TOKEN`：已有 OAuth Bearer Token 时使用，优先级高于 API Key。
- `CODEBUDDY_BASE_URL`：配合 API Key 使用第三方 OpenAI 兼容服务。

不用 API Key 时，进入 Runner 容器后以该 Agent 的 `HOME` 交互式登录：

```bash
docker exec -it -u agent -e HOME=/data/home/<agent_id> -e TERM=xterm-256color -w /data/home/<agent_id> \
  <runner 容器> codebuddy
# 在 TUI 中输入 /login，按提示在浏览器中完成登录，然后 /exit
```

Linux 上登录凭证保存在系统 keyring，没有 keyring 时（CLI 源码显示）保存在 `<home_dir>/.local/share/CodeBuddyExtension/Data/Public/auth/`，各 Agent 互相隔离。容器内无浏览器时登录流程能否完成未验证，Runner 中优先使用 API Key。

建议在 Agent 的 `env` 中设置 `DISABLE_AUTOUPDATER=1`（CLI 以非 root 用户运行，无法更新全局安装）和 `CODEBUDDY_CODE_DISABLE_BACKGROUND_TASKS=1`（`-p` 单次模式不支持后台任务，文档建议关闭）。

## MCP 配置位置

底座不再管理 MCP。MCP 服务器在 CodeBuddy 自己的配置里设置：

- 用户级：`<home_dir>/.codebuddy/.mcp.json`（在 Runner 中以该 Agent 的 `HOME` 执行 `codebuddy mcp add --scope user ...` 写入）。
- 项目级：工作目录下的 `.mcp.json`。文档说明项目级 MCP 首次连接需要用户批准，非交互模式下可能无法使用，优先用用户级。

`home_dir` 默认是 `/data/home/<agent_id>`。

## Runner 镜像安装

Debian bookworm + Node 22（CLI 要求 Node ≥ 18.20.8）：

```dockerfile
RUN npm install -g @tencent-ai/codebuddy-code@2.190.0 && codebuddy --version
```

可执行文件为 `/usr/local/bin/codebuddy`（同一个包还提供 `cbc` 别名）。

## 开发与测试

测试只依赖标准库，可以脱离宿主运行：

```bash
cd backend
python -m unittest tasknexus_ai_codebuddy.tests -v
```

`backend/tasknexus_ai_codebuddy/fixtures/` 下有真实 CLI 输出（未登录的失败路径）和按文档、CLI 源码手写的成功路径，说明见该目录的 `README.md`。**成功路径（正文、思考、工具调用、用量）的 fixture 来自文档，需要在 Runner 中配置凭证后重新录制。**

打包：

```bash
python ops/plugins/build_plugin.py tasknexus-plugin-ai-codebuddy --strict-imports
```
