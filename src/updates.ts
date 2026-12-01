// Auto-updates from GitHub releases (see scripts/release.ps1 for how releases are signed).
import { useEffect, useState } from "react";
import { check, type Update } from "@tauri-apps/plugin-updater";
import { relaunch } from "@tauri-apps/plugin-process";
import { invoke } from "@tauri-apps/api/core";

const SIX_HOURS = 6 * 60 * 60 * 1000;

const logError = (e: unknown) => invoke("log_message", { message: `update check: ${e}` }).catch(() => {});

/** The newer version waiting to be installed, if any. Checks on start and every six hours. */
export function useUpdate(enabled: boolean) {
  const [update, setUpdate] = useState<Update | null>(null);
  useEffect(() => {
    if (!enabled) return;
    const run = () => check().then(setUpdate).catch(logError);
    const first = setTimeout(run, 20_000); // let the dock settle first
    const id = setInterval(run, SIX_HOURS);
    return () => {
      clearTimeout(first);
      clearInterval(id);
    };
  }, [enabled]);
  return update;
}

/** Checks right now. Resolves to the new version number, or null if this is the latest. */
export async function checkNow(): Promise<string | null> {
  const u = await check();
  return u ? u.version : null;
}

/** Downloads and installs the update, then restarts the dock on the new version. */
export async function installUpdate(u: Update) {
  await u.downloadAndInstall();
  await relaunch();
}
