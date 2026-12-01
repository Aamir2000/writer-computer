export function getFileExtension(path: string): string {
  const lastDot = path.lastIndexOf(".");
  const lastSlash = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  if (lastDot <= lastSlash + 1) return "";
  return path.slice(lastDot + 1);
}

const WINDOWS_ABSOLUTE_PATH = /^[A-Za-z]:[\\/]/;
const UNC_ABSOLUTE_PATH = /^(?:\/\/|\\\\)[^/\\]+[/\\][^/\\]+(?:[/\\]|$)/;
const EXPLICIT_URL_SCHEME = /^[A-Za-z][A-Za-z\d+.-]*:/;
const MARKDOWN_ESCAPABLE = new Set(`!"#$%&'()*+,-./:;<=>?@[\\]^_\`{|}~ \t`.split(""));

export function isAbsolutePath(path: string): boolean {
  return WINDOWS_ABSOLUTE_PATH.test(path) || UNC_ABSOLUTE_PATH.test(path) || path.startsWith("/");
}

export function ensureTrailingSlash(path: string): string {
  if (!path) return "/";
  return path.endsWith("/") ? path : `${path}/`;
}

export function joinPath(base: string, ...segments: string[]): string {
  let result = base.replace(/\\/g, "/");
  for (const segment of segments) {
    const cleaned = segment.replace(/\\/g, "/").replace(/^\/+/, "");
    if (!cleaned) continue;
    result = result.endsWith("/") ? `${result}${cleaned}` : `${result}/${cleaned}`;
  }
  return result;
}

export type LinkTarget =
  | { kind: "internal"; path: string; anchor?: string }
  | { kind: "same-doc-anchor"; anchor: string }
  | { kind: "external-url"; url: string }
  | { kind: "external-path"; path: string };

function splitLinkHref(href: string): string {
  const hashIndex = href.indexOf("#");
  const queryIndex = href.indexOf("?");
  const splitIndex =
    hashIndex === -1 ? queryIndex : queryIndex === -1 ? hashIndex : Math.min(hashIndex, queryIndex);
  return splitIndex === -1 ? href : href.slice(0, splitIndex);
}

function extractAnchor(href: string): string | undefined {
  const hashIndex = href.indexOf("#");
  if (hashIndex === -1) return undefined;
  const anchor = href.slice(hashIndex + 1);
  return anchor ? decodeLinkPath(anchor) : undefined;
}

export function decodeLinkPath(path: string): string {
  try {
    return decodeURIComponent(path);
  } catch {
    return path;
  }
}

function unescapeMarkdownDestination(path: string): string {
  let result = "";
  for (let index = 0; index < path.length; index++) {
    const char = path[index]!;
    const next = path[index + 1];
    if (char === "\\" && next && MARKDOWN_ESCAPABLE.has(next)) {
      result += next;
      index++;
      continue;
    }
    result += char;
  }
  return result;
}

export function normalizeMarkdownDestination(destination: string): string {
  let normalized = destination.trim();
  if (normalized.startsWith("<") && normalized.endsWith(">")) {
    normalized = normalized.slice(1, -1).trim();
  }
  return unescapeMarkdownDestination(normalized);
}

export function normalizeLocalMarkdownDestination(destination: string): string {
  return decodeLinkPath(normalizeMarkdownDestination(destination));
}

export function formatMarkdownDestination(destination: string): string {
  if (!/[\s<>]/.test(destination)) return destination;
  const escaped = destination.replace(/</g, "%3C").replace(/>/g, "%3E");
  return `<${escaped}>`;
}

export function normalizePath(path: string): string {
  const normalized = path.replace(/\\/g, "/");
  const isUnc = UNC_ABSOLUTE_PATH.test(normalized);
  const isWindowsAbsolute = !isUnc && WINDOWS_ABSOLUTE_PATH.test(normalized);
  const hasLeadingSlash = !isUnc && normalized.startsWith("/");
  const parts = normalized.split("/");
  const stack: string[] = [];
  const rootDepth = isUnc ? 2 : isWindowsAbsolute ? 1 : 0;

  for (const part of parts) {
    if (!part || part === ".") continue;
    if (part === "..") {
      const last = stack[stack.length - 1];
      if (last && last !== ".." && stack.length > rootDepth) {
        stack.pop();
        continue;
      }
      if (!isUnc && !isWindowsAbsolute && !hasLeadingSlash) stack.push(part);
      continue;
    }
    stack.push(part);
  }

  if (isUnc) {
    return `//${stack.join("/")}`;
  }

  if (isWindowsAbsolute) {
    const [drive, ...rest] = stack;
    return rest.length === 0 ? `${drive}/` : `${drive}/${rest.join("/")}`;
  }

  if (hasLeadingSlash) {
    return stack.length === 0 ? "/" : `/${stack.join("/")}`;
  }

  return stack.join("/");
}

function resolvePath(baseDir: string, target: string): string {
  if (isAbsolutePath(target)) {
    return normalizePath(target);
  }
  return normalizePath(joinPath(baseDir, target));
}

function isPathInsideRoot(path: string, root: string): boolean {
  const normalizedPath = normalizePath(path);
  const normalizedRoot = normalizePath(root);
  if (normalizedPath === normalizedRoot) return true;
  return normalizedPath.startsWith(ensureTrailingSlash(normalizedRoot));
}

export type FileExistsFn = (path: string) => boolean | Promise<boolean>;

export async function resolveLinkTarget(
  href: string,
  currentFilePath: string,
  workspaceRoot?: string | null,
  fileExists?: FileExistsFn,
): Promise<LinkTarget | null> {
  const trimmed = normalizeMarkdownDestination(href);
  if (!trimmed) return null;
  if (trimmed.startsWith("#")) {
    const anchor = extractAnchor(trimmed);
    return anchor ? { kind: "same-doc-anchor", anchor } : null;
  }
  if (EXPLICIT_URL_SCHEME.test(trimmed) && !WINDOWS_ABSOLUTE_PATH.test(trimmed)) {
    return { kind: "external-url", url: trimmed };
  }

  const target = splitLinkHref(trimmed);
  if (!target) return null;

  const anchor = extractAnchor(trimmed);
  const decodedTarget = decodeLinkPath(target);
  const resolvedPath = resolvePath(getParentDir(currentFilePath), decodedTarget);

  const extension = getFileExtension(resolvedPath).toLowerCase();
  const isMarkdown = extension === "md" || extension === "markdown";

  if (isMarkdown && (!workspaceRoot || isPathInsideRoot(resolvedPath, workspaceRoot))) {
    return { kind: "internal", path: resolvedPath, ...(anchor ? { anchor } : {}) };
  }

  // Probe for markdown files when the resolved path has no recognized extension.
  // For doc-corpus conventions (Hugo, Docusaurus, MDN, …), extensionless
  // absolute paths like `/docs/foo/bar/` are site-root-relative, so we probe
  // both their workspace-root mapping and their filesystem mapping.
  if (extension === "" && fileExists) {
    const bases: string[] = [resolvedPath.replace(/\/+$/, "")];
    const isPosixAbsolute =
      decodedTarget.startsWith("/") && !WINDOWS_ABSOLUTE_PATH.test(decodedTarget);
    if (isPosixAbsolute && workspaceRoot) {
      const rootRelative = normalizePath(
        `${workspaceRoot.replace(/\/$/, "")}${decodedTarget}`,
      ).replace(/\/+$/, "");
      if (!bases.includes(rootRelative)) bases.push(rootRelative);
    }

    for (const base of bases) {
      const candidates = [
        `${base}.md`,
        `${base}.markdown`,
        `${base}/index.md`,
        `${base}/index.markdown`,
        `${base}/README.md`,
      ];
      for (const candidate of candidates) {
        if (workspaceRoot && !isPathInsideRoot(candidate, workspaceRoot)) continue;
        if (await fileExists(candidate)) {
          return { kind: "internal", path: candidate, ...(anchor ? { anchor } : {}) };
        }
      }
    }
  }

  return { kind: "external-path", path: resolvedPath };
}

export function getFileStem(path: string): string {
  const name = getFileName(path);
  const lastDot = name.lastIndexOf(".");
  if (lastDot <= 0) return name;
  return name.slice(0, lastDot);
}

export function getFileName(path: string): string {
  const lastSlash = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  return path.slice(lastSlash + 1);
}

export function getRelativePath(fullPath: string, root: string): string {
  const normalized = fullPath.replace(/\\/g, "/");
  const rootPrefix = ensureTrailingSlash(root.replace(/\\/g, "/"));
  if (normalized.startsWith(rootPrefix)) {
    return normalized.slice(rootPrefix.length);
  }
  return normalized;
}

export function getParentDir(path: string): string {
  const normalized = path.replace(/\\/g, "/");
  if (UNC_ABSOLUTE_PATH.test(normalized)) {
    const trimmed = normalized.replace(/\/+$/, "");
    const parts = trimmed.slice(2).split("/");
    if (parts.length <= 2) return `//${parts.join("/")}`;
    parts.pop();
    return `//${parts.join("/")}`;
  }
  if (WINDOWS_ABSOLUTE_PATH.test(normalized)) {
    const trimmed = normalized.replace(/\/+$/, "");
    if (trimmed.length <= 2) return `${trimmed}/`;
    const lastSlash = trimmed.lastIndexOf("/");
    if (lastSlash <= 2) return `${trimmed.slice(0, 2)}/`;
    return trimmed.slice(0, lastSlash);
  }
  const lastSlash = normalized.lastIndexOf("/");
  if (lastSlash <= 0) return "/";
  return normalized.slice(0, lastSlash);
}

export function resolveImagePath(imageSrc: string, markdownDir: string): string {
  const normalizedSrc = normalizeMarkdownDestination(imageSrc);
  if (normalizedSrc.startsWith("http://") || normalizedSrc.startsWith("https://")) {
    return normalizedSrc;
  }
  const localSrc = decodeLinkPath(normalizedSrc);
  if (isAbsolutePath(localSrc)) return normalizePath(localSrc);
  return joinPath(markdownDir, localSrc);
}
