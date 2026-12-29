import { useSyncExternalStore } from "react";
import { usesDesktopPresentation } from "@/constants/presentation";
import { useHostRuntimeConnectionStatus } from "@/runtime/host-runtime";
import { getOnboardingModel } from "./internal/onboarding-instance";
import { useSetupHostServerId } from "./internal/use-setup-host";

/**
 * True while this launch may still open setup: it has not been decided, and the setup host is
 * connecting, or connected and loading its workspaces. Startup keeps its loading screen up
 * meanwhile, so a new user lands on setup rather than on the empty home first. False on phones,
 * where setup never opens, when there is no setup host, and while the host is unreachable.
 */
export const useIsSetupDecisionPending: () => boolean = usesDesktopPresentation
  ? useIsSetupDecisionPendingOnDesktop
  : () => false;

function useIsSetupDecisionPendingOnDesktop(): boolean {
  const model = getOnboardingModel();
  const state = useSyncExternalStore(model.subscribe, model.getState, model.getState);
  const serverId = useSetupHostServerId();
  const connectionStatus = useHostRuntimeConnectionStatus(serverId ?? "");
  if (state.status !== "deciding" || !serverId) return false;
  return connectionStatus !== "offline" && connectionStatus !== "error";
}
