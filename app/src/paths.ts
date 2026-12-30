const ARCHIVE = /\.(strata|zip|7z|rar|tar|tgz|tzst|txz|tar\.gz|tar\.xz|tar\.zst)$/i;
/** Opening one of these can run code, so it is confirmed first. */
const RUNNABLE = /\.(exe|com|scr|pif|bat|cmd|ps1|psm1|vbs|vbe|js|jse|wsf|wsh|msi|msp|hta|cpl|lnk|reg|jar|url|chm)$/i;

export const isArchive = (path: string) => ARCHIVE.test(path);
export const isRunnable = (path: string) => RUNNABLE.test(path);
export const baseName = (path: string) => path.split(/[\\/]/).filter(Boolean).pop() ?? path;
const separator = (path: string) => (path.includes("\\") ? "\\" : "/");

/** Parent folder; a drive root's parent is "" (the drive list). */
export function dirName(path: string) {
  const trimmed = path.replace(/[\\/]+$/, "");
  const at = Math.max(trimmed.lastIndexOf("\\"), trimmed.lastIndexOf("/"));
  if (at < 0) return "";
  const parent = trimmed.slice(0, at);
  return /^[a-z]:$/i.test(parent) || parent === "" ? parent + separator(path) : parent;
}

export const join = (dir: string, name: string) => dir.replace(/[\\/]+$/, "") + separator(dir) + name;
export const stem = (path: string) => baseName(path).replace(/(\.tar)?\.[^.]+$/i, "") || "archive";
/** Folder an archive extracts into by default: its own name, beside it. */
export const extractFolder = (archive: string) => join(dirName(archive), stem(archive));

export function formatSize(bytes: number) {
  const units = ["B", "KB", "MB", "GB", "TB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit++;
  }
  return unit === 0 ? `${bytes} B` : `${value.toFixed(1)} ${units[unit]}`;
}

export const formatCount = (n: number) => n.toLocaleString("en-US");

export function formatDate(seconds: number | null | undefined) {
  if (!seconds) return "";
  const d = new Date(seconds * 1000);
  const two = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())} ${two(d.getHours())}:${two(d.getMinutes())}`;
}

export function formatDuration(seconds: number) {
  if (!Number.isFinite(seconds) || seconds < 0) return "--:--";
  const s = Math.round(seconds);
  return `${String(Math.floor(s / 60)).padStart(2, "0")}:${String(s % 60).padStart(2, "0")}`;
}

export function typeName(name: string, isDir: boolean) {
  if (isDir) return "File folder";
  if (isArchive(name)) return "Archive";
  const dot = name.lastIndexOf(".");
  return dot > 0 ? `${name.slice(dot + 1).toUpperCase()} file` : "File";
}
