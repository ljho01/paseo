import { useTranslation } from "react-i18next";
import { WorkspaceTabPresentationResolver } from "@/screens/workspace/workspace-tab-presentation";
import type { WorkspaceTabDescriptor } from "@/screens/workspace/workspace-tabs-types";
import type { WorkspaceRef } from "@/workspace/ref";
import { useWindowTitle } from "./window-title";

function DocumentTitleEffect({
  label,
  titleState,
}: {
  label: string;
  titleState: "ready" | "loading";
}) {
  const { t } = useTranslation();
  useWindowTitle(
    titleState === "loading"
      ? t("workspace.tabs.loading")
      : label.trim() || t("workspace.tabs.fallback.workspace"),
  );

  return null;
}

/** Titles the window after a tab, following the name its panel gives it. */
export function TabDocumentTitle({
  tab,
  workspace,
}: {
  tab: WorkspaceTabDescriptor;
  workspace: WorkspaceRef;
}) {
  return (
    <WorkspaceTabPresentationResolver tab={tab} workspace={workspace}>
      {(presentation) => (
        <DocumentTitleEffect label={presentation.label} titleState={presentation.titleState} />
      )}
    </WorkspaceTabPresentationResolver>
  );
}
