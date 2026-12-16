"""CodeBuddy Code Provider 测试。

只导入 provider，可脱离宿主运行：在 backend 目录执行
    python -m unittest tasknexus_ai_codebuddy.tests -v
fixtures/*_auth_error.jsonl 是 @tencent-ai/codebuddy-code 2.190.0 未登录时的真实 stdout；
fixtures/doc_*.jsonl 按官方文档和 CLI 源码手写（见 fixtures/README.md），其余用例中的单行 JSON 按同一格式构造。
"""

import json
import unittest
from pathlib import Path

from .provider import SERVICE_NAME, SKIP_PERMISSIONS_FLAG, CodeBuddyProvider

FIXTURES = Path(__file__).resolve().parent / "fixtures"
AUTH_SESSION_ID = "01a254fa-964f-74bb-99f2-f697b4c5fb6f"
AUTH_TOOL_SESSION_ID = "01a254ff-07ae-7b67-bb89-4613e62036c8"
AUTH_ERROR = "Authentication required. Please use /login command to sign in to your account"
DOC_SESSION_ID = "01a25510-3c2e-7a41-9d0b-5f6e7a8b9c01"
DOC_TOOL_SESSION_ID = "01a25512-1f00-7d44-8b5c-334455667788"


def _request(**overrides):
    request = {
        "prompt": "只回复 OK",
        "executable": "codebuddy",
        "model": "",
        "native_session_id": "",
        "extra_args": [],
        "options": {},
    }
    request.update(overrides)
    return request


def _parse_lines(lines, provider=None):
    provider = provider or CodeBuddyProvider()
    state = provider.create_parse_state()
    events = []
    for line in lines:
        events.extend(provider.parse_stdout_line(line, state))
    return events, state


def _parse_fixture(name):
    return _parse_lines((FIXTURES / name).read_text(encoding="utf-8").splitlines())


def _of(events, event_type):
    return [event for event in events if event["type"] == event_type]


def _joined(events, event_type):
    return "".join(event["text"] for event in _of(events, event_type))


def _assistant(text, message_id="g-1", with_message_id=True):
    payload = {
        "type": "assistant",
        "uuid": "e-" + message_id,
        "session_id": "s-1",
        "message": {"id": message_id, "content": [{"type": "text", "text": text}], "role": "assistant"},
        "parent_tool_use_id": None,
    }
    if with_message_id:
        payload["_messageId"] = message_id
    return json.dumps(payload)


def _result(**fields):
    payload = {"type": "result", "subtype": "success", "is_error": False, "session_id": "s-1"}
    payload.update(fields)
    return json.dumps(payload)


class MetadataTests(unittest.TestCase):
    def test_service_name(self):
        self.assertEqual(SERVICE_NAME, "ai.provider.codebuddy")

    def test_metadata_fields(self):
        metadata = CodeBuddyProvider().get_metadata()
        self.assertEqual(metadata["provider"], "codebuddy")
        self.assertEqual(metadata["display_name"], "CodeBuddy（WorkBuddy Code）")
        self.assertEqual(metadata["icon"], "icon-[ri--robot-2-line]")
        self.assertEqual(metadata["default_executable"], "codebuddy")
        self.assertTrue(metadata["supports_native_session"])
        self.assertTrue(metadata["supports_model_override"])
        self.assertIn("default-model", metadata["suggested_models"])
        self.assertEqual(
            metadata["secret_env_keys"],
            ["CODEBUDDY_API_KEY", "CODEBUDDY_AUTH_TOKEN"],
        )
        credential_types = {field["key"]: field["type"] for field in metadata["credential_fields"]}
        self.assertEqual(
            credential_types,
            {
                "CODEBUDDY_API_KEY": "secret",
                "CODEBUDDY_AUTH_TOKEN": "secret",
                "CODEBUDDY_BASE_URL": "url",
                "CODEBUDDY_INTERNET_ENVIRONMENT": "select",
            },
        )
        self.assertEqual(len(metadata["option_fields"]), 1)
        field = metadata["option_fields"][0]
        self.assertEqual(field["key"], "skip_permissions")
        self.assertEqual(field["scope"], "runtime")
        self.assertEqual(metadata["supported_presets"], {"execution_mode": ["read_only", "workspace_edit", "auto"]})
        provider = CodeBuddyProvider()
        self.assertEqual(provider.resolve_presets({"execution_mode": "read_only"}), {"skip_permissions": False})
        self.assertEqual(provider.resolve_presets({"execution_mode": "workspace_edit"}), {"skip_permissions": False})
        self.assertEqual(provider.resolve_presets({"execution_mode": "auto"}), {"skip_permissions": True})
        self.assertEqual(field["type"], "bool")
        self.assertIs(field["default"], False)
        self.assertIs(field["dangerous"], True)

    def test_metadata_is_a_copy(self):
        provider = CodeBuddyProvider()
        provider.get_metadata()["option_fields"].clear()
        self.assertEqual(len(provider.get_metadata()["option_fields"]), 1)

    def test_version_command(self):
        self.assertEqual(
            CodeBuddyProvider().build_version_command("/usr/local/bin/codebuddy"),
            ["/usr/local/bin/codebuddy", "--version"],
        )
        self.assertEqual(CodeBuddyProvider().build_version_command(""), ["codebuddy", "--version"])


class BuildCommandTests(unittest.TestCase):
    BASE = ["codebuddy", "-p", "--output-format", "stream-json", "--include-partial-messages"]

    def test_first_turn(self):
        command = CodeBuddyProvider().build_command(_request())
        self.assertEqual(command["argv"], self.BASE)
        self.assertEqual(command["stdin"], "只回复 OK")

    def test_prompt_never_in_argv(self):
        command = CodeBuddyProvider().build_command(_request(prompt="--help 不是参数"))
        self.assertNotIn("--help 不是参数", command["argv"])
        self.assertEqual(command["stdin"], "--help 不是参数")

    def test_resume_model_options_and_extra_args_order(self):
        command = CodeBuddyProvider().build_command(
            _request(
                executable="/usr/local/bin/codebuddy",
                model="deep-model",
                native_session_id=AUTH_SESSION_ID,
                extra_args=["--max-turns", "20"],
                options={"skip_permissions": True},
            )
        )
        self.assertEqual(
            command["argv"],
            ["/usr/local/bin/codebuddy"]
            + self.BASE[1:]
            + ["--model", "deep-model", "--resume", AUTH_SESSION_ID, SKIP_PERMISSIONS_FLAG, "--max-turns", "20"],
        )
        self.assertEqual(SKIP_PERMISSIONS_FLAG, "--dangerously-skip-permissions")

    def test_skip_permissions_off_by_default(self):
        provider = CodeBuddyProvider()
        for options in ({}, {"skip_permissions": False}, {"skip_permissions": None}, {"skip_permissions": "false"}):
            self.assertNotIn(SKIP_PERMISSIONS_FLAG, provider.build_command(_request(options=options))["argv"], options)
        self.assertNotIn("-y", provider.build_command(_request())["argv"])

    def test_skip_permissions_accepts_bool_like_values(self):
        provider = CodeBuddyProvider()
        for value in (True, 1, "true", "1", "yes", "on"):
            argv = provider.build_command(_request(options={"skip_permissions": value}))["argv"]
            self.assertEqual(argv[-1], SKIP_PERMISSIONS_FLAG, value)

    def test_invalid_options_rejected(self):
        provider = CodeBuddyProvider()
        for value in ("maybe", 2, ["true"], {"on": True}):
            with self.assertRaises(ValueError, msg=repr(value)):
                provider.build_command(_request(options={"skip_permissions": value}))
        with self.assertRaises(ValueError):
            provider.build_command(_request(extra_args="--verbose"))
        with self.assertRaises(ValueError):
            provider.build_command(_request(options=["skip_permissions"]))

    def test_unknown_option_keys_are_ignored(self):
        command = CodeBuddyProvider().build_command(_request(options={"permission_mode": "plan"}))
        self.assertEqual(command["argv"], self.BASE)

    def test_empty_executable_falls_back_to_default(self):
        command = CodeBuddyProvider().build_command(_request(executable=""))
        self.assertEqual(command["argv"][0], "codebuddy")


class RecordedFixtureTests(unittest.TestCase):
    """CodeBuddy 2.190.0 未登录时的真实输出：退出码 0，错误在 result 里。"""

    def test_first_turn_auth_error(self):
        events, state = _parse_fixture("first_turn_auth_error.jsonl")
        self.assertEqual(_of(events, "session"), [{"type": "session", "native_session_id": AUTH_SESSION_ID}])
        self.assertEqual(state["session_id"], AUTH_SESSION_ID)
        # CLI 先把错误当作一条 assistant 消息输出，再在 result 里报告同一个错误；正文里不重复。
        self.assertEqual(_of(events, "delta"), [])
        self.assertEqual(_of(events, "message"), [])
        self.assertEqual(_of(events, "error"), [{"type": "error", "message": AUTH_ERROR}])
        self.assertEqual(
            _of(events, "usage"),
            [{"type": "usage", "input_tokens": 0, "output_tokens": 0, "cache_read_tokens": 0, "duration_ms": 74}],
        )
        self.assertEqual([event["type"] for event in events], ["session", "error", "usage"])
        # 退出码为 0 且已经报过错，finalize 不再追加事件。
        self.assertEqual(CodeBuddyProvider().finalize(0, "", state), [])
        self.assertEqual(CodeBuddyProvider().finalize(1, "boom", state), [])

    def test_resume_keeps_session_id(self):
        events, _ = _parse_fixture("resume_auth_error.jsonl")
        self.assertEqual(_of(events, "session"), [{"type": "session", "native_session_id": AUTH_SESSION_ID}])
        self.assertEqual(_of(events, "error"), [{"type": "error", "message": AUTH_ERROR}])
        self.assertEqual(_of(events, "delta"), [])
        self.assertEqual(_of(events, "usage")[0]["duration_ms"], 70)

    def test_tool_call_prompt_without_login(self):
        events, _ = _parse_fixture("tool_call_auth_error.jsonl")
        self.assertEqual(_of(events, "session")[0]["native_session_id"], AUTH_TOOL_SESSION_ID)
        self.assertEqual(_of(events, "tool_call"), [])
        self.assertEqual(_of(events, "error"), [{"type": "error", "message": AUTH_ERROR}])


class DocFixtureTests(unittest.TestCase):
    """按文档 / CLI 源码手写的成功路径，需在 Runner 中重新录制。"""

    def test_first_turn_streams_thinking_and_text(self):
        events, state = _parse_fixture("doc_first_turn.jsonl")
        self.assertEqual(_of(events, "session"), [{"type": "session", "native_session_id": DOC_SESSION_ID}])
        self.assertEqual(_joined(events, "thought"), "The user wants exactly \"OK\".")
        # 有 partial messages 时，完整 assistant 帧里的思考和正文不能再发一次。
        self.assertEqual([event["text"] for event in _of(events, "delta")], ["O", "K"])
        self.assertEqual(_of(events, "message"), [{"type": "message", "text": "OK"}])
        self.assertEqual(_of(events, "error"), [])
        self.assertEqual(
            _of(events, "usage"),
            [
                {
                    "type": "usage",
                    "input_tokens": 18234,
                    "output_tokens": 12,
                    "cache_read_tokens": 17920,
                    "duration_ms": 2310,
                }
            ],
        )
        self.assertEqual(CodeBuddyProvider().finalize(0, "", state), [])

    def test_resume_uses_turn_usage_not_session_total(self):
        events, _ = _parse_fixture("doc_resume.jsonl")
        self.assertEqual(_of(events, "session"), [{"type": "session", "native_session_id": DOC_SESSION_ID}])
        self.assertEqual(_joined(events, "delta"), "You asked me to reply \"OK\".")
        self.assertEqual(_of(events, "message")[0]["text"], "You asked me to reply \"OK\".")
        usage = _of(events, "usage")[0]
        # result.usage 是会话累计（36535 / 21），本轮只有 turnUsage 中的 18301 / 9。
        self.assertEqual(usage["input_tokens"], 18301)
        self.assertEqual(usage["output_tokens"], 9)
        self.assertEqual(usage["cache_read_tokens"], 18176)
        self.assertNotIn("cost_usd", usage)

    def test_tool_call(self):
        events, _ = _parse_fixture("doc_tool_call.jsonl")
        self.assertEqual(_of(events, "session")[0]["native_session_id"], DOC_TOOL_SESSION_ID)
        self.assertEqual(
            _of(events, "tool_call"),
            [{"type": "tool_call", "id": "call_7f3a9c2e1b4d", "name": "Glob", "input": {"pattern": "*"}}],
        )
        self.assertEqual(
            _of(events, "tool_result"),
            [{"type": "tool_result", "id": "call_7f3a9c2e1b4d", "output": "No files found", "is_error": False}],
        )
        self.assertEqual(_joined(events, "delta"), "I'll list the files in the current directory.\n\nDONE")
        self.assertEqual(_of(events, "message"), [{"type": "message", "text": "DONE"}])
        ordered = [event["type"] for event in events if event["type"] in ("tool_call", "tool_result", "message", "usage")]
        self.assertEqual(ordered, ["tool_call", "tool_result", "message", "usage"])
        usage = _of(events, "usage")[0]
        self.assertEqual((usage["input_tokens"], usage["output_tokens"]), (18410 + 18520, 41 + 3))


class LineParseTests(unittest.TestCase):
    def test_unparseable_lines_return_empty(self):
        provider = CodeBuddyProvider()
        state = provider.create_parse_state()
        for line in [
            "",
            "   ",
            "not json",
            "{broken",
            "[1, 2]",
            "42",
            '{"type": "unknown"}',
            '{"type": "stream_event", "event": "oops"}',
            '{"type": "assistant", "message": null}',
            '{"type": "assistant", "message": {"content": "text"}}',
            '{"type": "user", "message": {"content": "plain prompt"}}',
            '{"type": "system", "subtype": "status", "status": null}',
            '{"type": "system", "subtype": "usage_update", "_meta": {}}',
            '{"type": "system", "subtype": "task_started", "task_id": "t-1"}',
        ]:
            self.assertEqual(provider.parse_stdout_line(line, state), [], line)
        self.assertEqual(provider.parse_stdout_line(None, state), [])

    def test_assistant_text_without_partial_messages_becomes_delta(self):
        events, _ = _parse_lines(
            [
                json.dumps({"type": "assistant", "_messageId": "g-1", "message": {"id": "g-1", "content": [
                    {"type": "thinking", "thinking": "想一想"},
                ]}}),
                _assistant("第一段", "g-1"),
                _assistant("第二段", "g-2"),
            ]
        )
        self.assertEqual(_joined(events, "thought"), "想一想")
        self.assertEqual(_joined(events, "delta"), "第一段\n\n第二段")

    def test_cli_generated_text_is_kept_when_not_an_error(self):
        # 没有 _messageId 的 assistant 文本先暂存，下一条内容行到来时按原顺序放出。
        events, state = _parse_lines(
            [
                _assistant("CLI 提示", "e-1", with_message_id=False),
                json.dumps({"type": "system", "subtype": "usage_update"}),
                _result(result="最终回答"),
            ]
        )
        self.assertEqual(_joined(events, "delta"), "CLI 提示")
        self.assertEqual([event["type"] for event in events], ["session", "delta", "message"])
        self.assertEqual(state["held_texts"], [])

    def test_cli_generated_text_flushed_before_next_content(self):
        events, _ = _parse_lines(
            [
                _assistant("CLI 提示", "e-1", with_message_id=False),
                _assistant("模型正文", "g-2"),
            ]
        )
        self.assertEqual(_joined(events, "delta"), "CLI 提示\n\n模型正文")

    def test_cli_generated_text_dropped_only_when_it_matches_the_error(self):
        events, _ = _parse_lines(
            [
                _assistant("Authentication failed. Please use /login command to sign in to your account", "e-1", with_message_id=False),
                _result(subtype="error_during_execution", is_error=True, errors=["Something else"]),
            ]
        )
        self.assertEqual(_joined(events, "delta"), "Authentication failed. Please use /login command to sign in to your account")
        self.assertEqual(_of(events, "error"), [{"type": "error", "message": "Something else"}])

    def test_held_text_flushed_by_finalize(self):
        provider = CodeBuddyProvider()
        events, state = _parse_lines([_assistant("只有这一句", "e-1", with_message_id=False)], provider)
        self.assertEqual(events, [])
        self.assertEqual(provider.finalize(0, "", state), [{"type": "delta", "text": "只有这一句"}])

    def test_session_emitted_once(self):
        init = json.dumps({"type": "system", "subtype": "init", "session_id": "s-1"})
        result = _result(result="ok", session_id="s-2")
        events, _ = _parse_lines([init, init, result])
        self.assertEqual(_of(events, "session"), [{"type": "session", "native_session_id": "s-1"}])

    def test_session_from_result_when_init_missing(self):
        events, _ = _parse_lines([_result(result="ok", session_id="s-9")])
        self.assertEqual(_of(events, "session"), [{"type": "session", "native_session_id": "s-9"}])

    def test_tool_result_list_content_and_error_flag(self):
        line = json.dumps({"type": "user", "message": {"role": "user", "content": [{
            "type": "tool_result",
            "tool_use_id": "call_1",
            "is_error": True,
            "content": [{"type": "text", "text": "permission denied"}, {"type": "image", "source": {}}],
        }]}})
        events, _ = _parse_lines([line])
        self.assertEqual(events, [{"type": "tool_result", "id": "call_1", "output": "permission denied\n[image]", "is_error": True}])

    def test_subagent_stream_is_not_mixed_into_reply(self):
        line = json.dumps({
            "type": "stream_event",
            "parent_tool_use_id": "call_agent",
            "event": {"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "子任务输出"}},
        })
        events, _ = _parse_lines([line])
        self.assertEqual(events, [])

    def test_stream_dedup_uses_frame_message_id(self):
        # message_start 缺少 message.id 时，用帧上的 _messageId 识别已流式输出的消息。
        events, _ = _parse_lines(
            [
                json.dumps({"type": "stream_event", "_messageId": "g-7", "event": {"type": "message_start", "message": {}}}),
                json.dumps({"type": "stream_event", "_messageId": "g-7", "event": {
                    "type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "流式"}}}),
                _assistant("流式", "g-7"),
            ]
        )
        self.assertEqual(_joined(events, "delta"), "流式")

    def test_error_result_falls_back_to_result_text(self):
        events, _ = _parse_lines([_result(subtype="error_max_turns", is_error=True, result="Reached max turns")])
        self.assertEqual(_of(events, "error"), [{"type": "error", "message": "Reached max turns"}])
        self.assertEqual(_of(events, "message"), [])

    def test_error_result_joins_errors_list(self):
        events, _ = _parse_lines([_result(subtype="error_during_execution", is_error=True, errors=["first", "second"])])
        self.assertEqual(_of(events, "error"), [{"type": "error", "message": "first; second"}])

    def test_error_result_without_details(self):
        events, _ = _parse_lines([_result(subtype="error_during_execution", is_error=True)])
        self.assertIn("error_during_execution", _of(events, "error")[0]["message"])

    def test_usage_falls_back_to_result_usage(self):
        events, _ = _parse_lines([_result(
            result="ok",
            duration_ms=12,
            total_cost_usd=0.25,
            usage={"input_tokens": 100, "output_tokens": 7, "cache_read_input_tokens": 60, "cache_creation_input_tokens": 5},
        )])
        self.assertEqual(
            _of(events, "usage"),
            [{"type": "usage", "input_tokens": 100, "output_tokens": 7, "cache_read_tokens": 60, "cost_usd": 0.25, "duration_ms": 12}],
        )

    def test_usage_with_anthropic_style_input_tokens(self):
        # input_tokens 小于缓存之和时按 Anthropic 口径处理：全部输入 = input + 缓存读 + 缓存写。
        events, _ = _parse_lines([_result(result="ok", _meta={"codebuddy.ai/turnUsage": {"total": {"usage": {
            "input_tokens": 3, "output_tokens": 5, "cache_read_input_tokens": 900, "cache_creation_input_tokens": 40,
        }}}})])
        usage = _of(events, "usage")[0]
        self.assertEqual(usage["input_tokens"], 943)
        self.assertEqual(usage["cache_read_tokens"], 900)

    def test_zero_cost_is_not_reported(self):
        events, _ = _parse_lines([_result(result="ok", total_cost_usd=0, usage={"input_tokens": 1, "output_tokens": 1})])
        self.assertNotIn("cost_usd", _of(events, "usage")[0])


class FinalizeTests(unittest.TestCase):
    def test_success_returns_nothing(self):
        provider = CodeBuddyProvider()
        self.assertEqual(provider.finalize(0, "warning on stderr", provider.create_parse_state()), [])

    def test_non_zero_exit_uses_stderr_tail(self):
        provider = CodeBuddyProvider()
        stderr = "x" * 5000 + "No conversation found with session ID: abc"
        events = provider.finalize(1, stderr, provider.create_parse_state())
        self.assertEqual(len(events), 1)
        self.assertEqual(events[0]["type"], "error")
        self.assertTrue(events[0]["message"].endswith("No conversation found with session ID: abc"))
        self.assertLessEqual(len(events[0]["message"]), 2000)

    def test_non_zero_exit_without_stderr(self):
        provider = CodeBuddyProvider()
        events = provider.finalize(137, "", provider.create_parse_state())
        self.assertEqual(events[0]["type"], "error")
        self.assertIn("137", events[0]["message"])

    def test_non_zero_exit_flushes_held_text_before_error(self):
        provider = CodeBuddyProvider()
        _, state = _parse_lines([_assistant("半截提示", "e-1", with_message_id=False)], provider)
        events = provider.finalize(2, "crashed", state)
        self.assertEqual([event["type"] for event in events], ["delta", "error"])
        self.assertEqual(events[1]["message"], "crashed")


    def test_dynamic_mcp_command_and_temp_file(self):
        provider = CodeBuddyProvider()
        self.assertTrue(provider.get_metadata()["supports_dynamic_mcp"])
        command = provider.build_command(
            {
                "prompt": "hi",
                "runtime_dir": "/data/workspaces/1/.tn_runtime/9",
                "mcp_servers": [{"name": "gat", "transport": "http", "url": "http://backend:8000/mcp", "headers": {}}],
            }
        )
        self.assertIn("--mcp-config", command["argv"])
        self.assertEqual(command["temp_files"][0]["rel_path"], "mcp.json")


class ListModelsTests(unittest.TestCase):
    def test_build_list_models_command_and_parse_help_output(self):
        provider = CodeBuddyProvider()
        self.assertEqual(provider.build_list_models_command(""), ["codebuddy", "--help"])
        help_stdout = (
            "Options:\n"
            "  --model <model>  Model for the current session. Currently supported:\n"
            "                   (default-model, deep-model, fast-model)\n"
        )
        self.assertEqual(
            provider.parse_models_output(help_stdout),
            ["default-model", "deep-model", "fast-model"],
        )

    def test_list_models_via_custom_base_url(self):
        from unittest.mock import patch

        class FakeResponse:
            def __enter__(self):
                return self

            def __exit__(self, *args):
                return False

            def read(self):
                return json.dumps({"data": [{"id": "glm-5"}, {"id": "deepseek-v3"}]}).encode("utf-8")

        captured = {}

        def fake_urlopen(request, timeout=None):
            captured["url"] = request.full_url
            captured["headers"] = dict(request.header_items())
            return FakeResponse()

        with patch("urllib.request.urlopen", side_effect=fake_urlopen):
            models = CodeBuddyProvider().list_models({
                "env": {
                    "CODEBUDDY_BASE_URL": "https://cb-proxy.example.com",
                    "CODEBUDDY_API_KEY": "cb-key",
                },
            })
        self.assertEqual(models, ["glm-5", "deepseek-v3"])
        self.assertEqual(captured["url"], "https://cb-proxy.example.com/v1/models")
        self.assertEqual(captured["headers"]["Authorization"], "Bearer cb-key")

    def test_list_models_without_base_url_returns_empty_for_cli(self):
        self.assertEqual(CodeBuddyProvider().list_models({"env": {"CODEBUDDY_API_KEY": "cb-key"}}), [])


class ModuleProviderTests(unittest.TestCase):
    def test_set_module_version_and_after_save(self):
        import importlib
        import sys
        import types
        from unittest import mock

        stored = {}

        class FakeRecord:
            def __init__(self, config):
                self.config = config

        class FakeManager:
            def filter(self, plugin_id):
                record = FakeRecord(dict(stored[plugin_id])) if plugin_id in stored else None
                return mock.Mock(first=lambda: record)

            def update_or_create(self, plugin_id, defaults):
                stored[plugin_id] = dict(defaults["config"])
                return FakeRecord(dict(stored[plugin_id])), True

        fake_models = types.ModuleType("plugin_system.models")
        fake_models.PluginGlobalConfig = types.SimpleNamespace(objects=FakeManager())
        fake_modules = mock.Mock()
        fake_modules.list_agents.return_value = [
            {"id": 1, "status": "ONLINE", "features": ["ai"]},
            {"id": 2, "status": "OFFLINE", "features": ["ai"]},
        ]
        fake_services = types.ModuleType("plugin_system.sdk.services")
        fake_services.get_service = lambda name: fake_modules if name == "client_agent.modules" else None

        patches = {
            "plugin_system.models": fake_models,
            "plugin_system.sdk.services": fake_services,
        }
        stubbed_base = "plugin_system.base" not in sys.modules
        if stubbed_base:
            class FakeHandler:
                def normalize_config(self, value):
                    return dict(value)

            fake_base = types.ModuleType("plugin_system.base")
            fake_base.PluginGlobalConfigHandler = FakeHandler
            fake_base.TaskNexusPlugin = object
            patches["plugin_system"] = types.ModuleType("plugin_system")
            patches["plugin_system.base"] = fake_base
            patches["plugin_system.sdk"] = types.ModuleType("plugin_system.sdk")

        module_name = f"{__package__}.plugin"
        try:
            with mock.patch.dict(sys.modules, patches):
                plugin_module = importlib.import_module(module_name)
                provider = plugin_module.CodeBuddyModuleProvider()
                self.assertEqual(provider.set_module_version(plugin_module.MODULE_ID, "1.2.3"), "1.2.3")
                self.assertEqual(stored[plugin_module.PLUGIN_ID], {"cli_version": "1.2.3"})
                self.assertEqual(plugin_module.load_cli_version(), "1.2.3")
                fake_modules.list_agents.assert_called_once_with(feature="ai")
                fake_modules.trigger_sync.assert_called_once_with(1)

                fake_modules.trigger_sync.reset_mock()
                self.assertEqual(provider.set_module_version(plugin_module.MODULE_ID, ""), "")
                self.assertEqual(stored[plugin_module.PLUGIN_ID], {"cli_version": ""})
                fake_modules.trigger_sync.assert_called_once_with(1)

                with self.assertRaises(ValueError):
                    provider.set_module_version("ai.unknown", "1.2.3")
                with self.assertRaises(ValueError):
                    provider.set_module_version(plugin_module.MODULE_ID, "bad version!")
        finally:
            if stubbed_base:
                sys.modules.pop(module_name, None)


if __name__ == "__main__":
    unittest.main()
