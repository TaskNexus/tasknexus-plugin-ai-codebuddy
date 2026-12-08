# CodeBuddy Code 输出录制

## 真实输出（@tencent-ai/codebuddy-code 2.190.0）

CLI 用 `npm install --prefix <scratch>` 装在临时目录，在 Windows 开发机上以空目录为 cwd、prompt 通过 stdin 传入、默认权限模式、默认模型录制。为了不改动本机的用户配置，录制时 `HOME` / `USERPROFILE` 指向一个空的临时目录，所以 CLI 处于未登录状态，三次运行都只得到了失败路径：

| 文件 | 命令 | stdin |
| :-- | :-- | :-- |
| `first_turn_auth_error.jsonl` | `codebuddy -p --output-format stream-json` | `Reply with exactly: OK` |
| `resume_auth_error.jsonl` | `codebuddy -p --output-format stream-json --include-partial-messages --resume 01a254fa-964f-74bb-99f2-f697b4c5fb6f` | `What exact text did I ask you to reply with last time? Answer in under 8 words.` |
| `tool_call_auth_error.jsonl` | `codebuddy -p --output-format stream-json --include-partial-messages` | `Use the Glob tool with pattern * to list files in the current directory, then reply DONE.` |

三次运行的**退出码都是 0**，stderr 为空。这些输出确认了：

- prompt 从 stdin 读取：会话记录 `~/.codebuddy/projects/<cwd 转义>/<session_id>.jsonl` 中保存了 stdin 的内容；
- `system/init` 的 `session_id` 是会话 ID；`--resume <id>` 续聊时 CLI 报告同一个 `session_id`，新一轮追加到同一个会话文件（已核对文件内容）；
- `stream-json` 不需要 `--verbose`；
- 未登录时先输出一条 `assistant` 消息（正文就是错误文本，没有 `_messageId`），再输出 `result`：`subtype=error_during_execution`、`is_error=true`、错误在 `errors` 列表中，没有 `result` 字段；
- `system/status`、`system/usage_update` 是附加事件，`result._meta["codebuddy.ai/turnUsage"]` 是本轮用量。

脱敏：输出中没有密钥、邮箱或账户 ID；`cwd` 是录制机上的临时目录，保持原样。

## 来自文档（需在 Runner 中重新录制）

`doc_first_turn.jsonl`、`doc_resume.jsonl`、`doc_tool_call.jsonl` **不是真实输出**，是按以下资料手写的（`tools`、`slash_commands` 列表做了删减，ID 是编造的）：

- CodeBuddy Code 文档：Headless Mode、Stream-JSON Per-Turn Usage Events（`usage_update` / `turnUsage`）、Workflow stdio Protocol（声明与 Claude Code stream-json 对齐）；
- npm 包内 `dist/codebuddy-headless.js` 的 stream-json 输出代码：`StreamEventConverter`（`--include-partial-messages` 的 `stream_event` 帧，按 Claude 的 `message_start` / `content_block_*` / `message_delta` / `message_stop` 转换）、`StreamJsonMessageTransformers`（每个历史条目单独输出一条 `assistant` / `user` 帧：思考、正文、`tool_use` 各一条，同一次模型调用的帧共用 `message.id` 和 `_messageId`）。

覆盖：思考与正文增量、续聊时 `result.usage` 为会话累计值而 `turnUsage` 只含本轮、`tool_use` / `tool_result`、两次模型调用之间的正文分段。在 Runner 中配置好凭证后，应以上表的 prompt 重新录制成功路径并替换这三个文件。
