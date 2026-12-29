// The chat list beyond one screen. The chats come from seed-chats.mjs, so these scenes need a
// daemon of their own (PARITY_ROOT); without one they are not listed.
import { agentTab } from "../scenes.mjs";

const LONG = "Long conversation";
const PROMPTS = "Many prompts";

export default (state) => {
  if (!state.agents.some((agent) => agent.title === LONG)) return [];
  const open = (title) => async (ui) => {
    await ui.click(agentTab(state, title));
    await ui.wait(1_000);
  };
  const long = open(LONG);
  const scrollUp = async (ui) => {
    await long(ui);
    await ui.scroll("agent-chat-scroll", 0, -900);
  };
  const find = async (ui) => {
    await long(ui);
    await ui.press("Meta+f");
    await ui.type(null, "scroll anchor");
    await ui.wait(1_500);
  };
  return [
    { name: "stream-end", run: long },
    { name: "stream-detached", run: scrollUp },
    {
      name: "stream-jump-to-end",
      run: async (ui) => {
        await scrollUp(ui);
        await ui.click("scroll-to-bottom-button");
      },
    },
    // The outline needs a wider pane than the sidebar leaves it.
    ...[
      { name: "stream-outline", title: LONG },
      { name: "stream-outline-capped", title: PROMPTS },
      { name: "stream-outline-list", title: LONG, hover: "chat-outline-rail" },
    ].map(({ name, title, hover }) => ({
      name,
      keepsPointer: Boolean(hover),
      run: async (ui) => {
        await open(title)(ui);
        await ui.press("Meta+b");
        await ui.wait(1_000);
        if (hover) await ui.hover(hover);
      },
      leave: (ui) => ui.press("Meta+b"),
    })),
    { name: "stream-find", run: find, leave: (ui) => ui.press("Escape") },
    {
      name: "stream-find-next",
      run: async (ui) => {
        await find(ui);
        await ui.press("Enter");
        await ui.wait(700);
      },
      leave: (ui) => ui.press("Escape"),
    },
  ];
};
