export type Platform = "macos" | "windows" | "linux";

/** Detect the desktop platform from the webview user agent. */
export function detectPlatform(): Platform {
  if (typeof navigator === "undefined") return "linux";
  const ua = navigator.userAgent;
  if (/Mac|iPhone|iPad|iPod/i.test(ua)) return "macos";
  if (/Win/i.test(ua)) return "windows";
  return "linux";
}

export function isMacPlatform(platform: Platform = detectPlatform()): boolean {
  return platform === "macos";
}

/** Format a primary-modifier shortcut label (`⌘N` on macOS, `Ctrl+N` on Windows/Linux). */
export function formatModShortcut(key: string, platform: Platform = detectPlatform()): string {
  return isMacPlatform(platform) ? `⌘${key}` : `Ctrl+${key}`;
}
