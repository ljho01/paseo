// Dictation, voice mode and their settings. Talking needs a daemon with speech
// (daemon.mjs --voice); without its agent only the settings are listed.
import { agentTab } from "../scenes.mjs";

const AGENT = "Talk about the parser";
const TOGGLE_VOICE = "Meta+Shift+d";

export default (state) => {
  const settings = ["dictation.stt", "voiceMode.stt", "voiceMode.tts"].map((site) => ({
    name: `voice-provider-${site}`,
    run: async (ui) => {
      await ui.click("sidebar-settings");
      await ui.click("settings-host-section-voice");
      await ui.click(`voice-site-${site}`);
      await ui.wait(500);
    },
    leave: async (ui) => {
      await ui.press("Escape");
      await ui.click("settings-back-to-workspace");
    },
  }));
  if (!state.agents.some((agent) => agent.title === AGENT)) return settings;

  const open = async (ui) => {
    await ui.click(agentTab(state, AGENT));
    await ui.wait(1_000);
  };
  const listen = async (ui) => {
    await open(ui);
    await ui.press(TOGGLE_VOICE);
    // The host prepares the agent before the microphone opens.
    await ui.wait(4_000);
  };
  const stop = (ui) => ui.press(TOGGLE_VOICE);
  const [dictation] = settings;
  return [
    ...settings,
    {
      ...dictation,
      name: "voice-provider-local",
      run: async (ui) => {
        await dictation.run(ui);
        await ui.click("voice-provider-picker", { x: 20, y: 15 });
      },
    },
    { name: "voice-off", run: open },
    { name: "voice-listening", run: listen, leave: stop },
    {
      name: "voice-muted",
      run: async (ui) => {
        await listen(ui);
        await ui.press("Space");
      },
      leave: stop,
    },
    {
      name: "voice-dictation",
      run: async (ui) => {
        await open(ui);
        await ui.press("Meta+d");
        await ui.wait(500);
      },
      leave: (ui) => ui.press("Escape"),
    },
  ];
};
