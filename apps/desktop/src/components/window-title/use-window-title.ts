import { useEffect } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";

export function useWindowTitle(title: string) {
  useEffect(() => {
    document.title = title;
    // Update the native OS window title (shown in the Windows title bar and
    // taskbar). Fail-soft outside Tauri (browser playground, unit tests).
    try {
      void getCurrentWindow()
        .setTitle(title)
        .catch(() => {});
    } catch {
      // Not running inside a Tauri webview.
    }
  }, [title]);
}
