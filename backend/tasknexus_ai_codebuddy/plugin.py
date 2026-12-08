from plugin_system.base import TaskNexusPlugin

from .provider import SERVICE_NAME, CodeBuddyProvider

PLUGIN_ID = "ai_codebuddy"


class AiCodeBuddyPlugin(TaskNexusPlugin):
    plugin_id = PLUGIN_ID
    name = "AI Agent：CodeBuddy（WorkBuddy Code）"
    version = "1.0.0"
    description = "为 AI 底座插件提供腾讯 CodeBuddy Code（WorkBuddy Code）CLI 适配：命令构造、stream-json 解析与原生续聊。"

    def get_services(self) -> dict:
        return {SERVICE_NAME: CodeBuddyProvider()}
