/* oxlint-disable react-perf/jsx-no-jsx-as-prop, react-perf/jsx-no-new-function-as-prop, react-perf/jsx-no-new-object-as-prop -- Written as plugin authors write it. */
import { type PluginSurfaceProps, useSettings } from "@getpaseo/plugin/client";
import {
  Loading,
  SettingsAction,
  SettingsCard,
  SettingsGroup,
  SettingsInput,
  type SettingsInputHandle,
  SettingsRow,
  SettingsSection,
  SettingsSelect,
  SettingsSwitch,
} from "@getpaseo/plugin/client/ui";
import { useRef, useState } from "react";
import { Text } from "react-native";
import { preferences } from "../shared/contracts";

const DENSITIES = [
  { label: "Roomy", value: "roomy" },
  { label: "Tight", value: "tight" },
] as const;

export function Preferences({ theme }: PluginSurfaceProps) {
  const settings = useSettings(preferences);
  const field = useRef<SettingsInputHandle>(null);
  const [title, setTitle] = useState<string | null>(null);
  if (settings.status === "loading") return <Loading />;
  if (settings.status !== "ready") return <Text>{settings.error}</Text>;
  const { values, revision, saving } = settings;
  const save = (patch: Partial<typeof values>) => settings.save({ ...values, ...patch }, revision);
  return (
    <>
      <SettingsSection
        title="Display"
        info={<Text style={{ color: theme.colors.foreground }}>How the plugin draws itself.</Text>}
        trailing={<Text style={{ color: theme.colors.foregroundMuted }}>{saving ? "…" : ""}</Text>}
      >
        <SettingsCard testID="everywhere-settings">
          <SettingsSwitch
            testID="everywhere-badges"
            label="Badges"
            hint="Shows a badge on every workspace"
            value={values.badges}
            onValueChange={(badges) => void save({ badges })}
          />
          <SettingsSelect
            testID="everywhere-density"
            label="Density"
            value={values.density}
            options={DENSITIES}
            onValueChange={(density) => void save({ density })}
          />
          <SettingsInput
            ref={field}
            testID="everywhere-title"
            label="Title"
            placeholder="A title"
            initialValue={values.title}
            onChangeText={setTitle}
            error={settings.saveError}
          />
          <SettingsAction
            testID="everywhere-save"
            label="Save the title"
            actionLabel="Save"
            disabled={title === null || saving}
            onPress={() => void save({ title: title ?? values.title })}
          />
          <SettingsAction
            testID="everywhere-reset"
            label="Start again"
            hint="Puts back the defaults"
            actionLabel="Reset"
            onPress={() =>
              void settings.reset().then(() => field.current?.replaceText("Everywhere"))
            }
          />
        </SettingsCard>
      </SettingsSection>
      <SettingsGroup title="States">
        <SettingsCard>
          <SettingsRow label="A row" hint="With a hint">
            <Text style={{ color: theme.colors.foregroundMuted }}>Value</Text>
          </SettingsRow>
          <SettingsRow label="A failed row" error="This did not work" />
          <SettingsSwitch label="Disabled" value={false} disabled onValueChange={() => {}} />
          <SettingsInput
            label="Secret"
            secureTextEntry
            initialValue="hunter2"
            onChangeText={() => {}}
          />
        </SettingsCard>
      </SettingsGroup>
    </>
  );
}
