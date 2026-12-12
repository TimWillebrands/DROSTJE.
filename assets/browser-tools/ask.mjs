export const ASK_TOOL = "ask";
export const ASK_GUIDANCE = 'Ask a simple question in plain text. For structured input use show_artifact with placement="composer" and html containing a <form data-drostje="answer"> or data-drostje-send buttons. End the turn for artifact events. Never collect secrets or permissions this way.';

export function registerArtifactQuestions(api) {
  if (typeof api.on !== "function") return;
  const deactivate = () => {
    try {
      if (typeof api.getActiveTools !== "function" || typeof api.setActiveTools !== "function") return;
      const active = api.getActiveTools();
      if (!Array.isArray(active) || !active.includes(ASK_TOOL)) return;
      const result = api.setActiveTools(active.filter((name) => name !== ASK_TOOL));
      if (result && typeof result.catch === "function") result.catch(() => {});
    } catch {
    }
  };
  api.on("session_start", deactivate);
  api.on("before_agent_start", deactivate);
  api.on("tool_call", (event) =>
    event?.toolName === ASK_TOOL ? { block: true, reason: ASK_GUIDANCE } : undefined);
}
