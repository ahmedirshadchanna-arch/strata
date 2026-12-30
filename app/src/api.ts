import { invoke } from "@tauri-apps/api/core";

export type Entry = {
  path: string;
  is_dir: boolean;
  size: number;
  packed: number | null;
  modified: number | null;
  encrypted: boolean;
  method: string;
};
export type Listing = { format: string; editable: boolean; entries: Entry[] };
export type DirItem = { name: string; path: string; is_dir: boolean; size: number; modified: number | null };
export type Preview = { kind: "text" | "image" | "binary"; data: string; truncated: boolean };
export type Tick = { done: number; total: number; speed: number; current: string; cores: number[] };
export type Outcome = { message: string; skipped: number; path: string | null };

export type Job =
  | { kind: "create"; output: string; inputs: string[]; password: string | null; level: string; recovery: number }
  | { kind: "extract"; archive: string; destination: string; password: string | null; selection: string[] | null; conflict: string }
  | { kind: "test"; archive: string; password: string | null }
  | { kind: "add"; archive: string; inputs: string[]; password: string | null }
  | { kind: "remove"; archive: string; names: string[]; password: string | null }
  | { kind: "repair"; archive: string; output: string }
  | { kind: "unpack"; archive: string; entry: string; password: string | null };

export const api = {
  open: (path: string, password: string | null) => invoke<Listing>("open_archive", { path, password }),
  preview: (path: string, entry: string, size: number, password: string | null) =>
    invoke<Preview>("preview_entry", { path, entry, size, password }),
  run: (job: Job) => invoke<Outcome>("run_job", { job }),
  cancel: () => invoke<void>("cancel_job"),
  launchInfo: () => invoke<{ args: string[]; home: string }>("launch_info"),
  listDir: (path: string) => invoke<DirItem[]>("list_dir", { path }),
  openFile: (path: string) => invoke<void>("open_file", { path }),
  recycle: (paths: string[]) => invoke<void>("recycle", { paths }),
  exists: (path: string) => invoke<boolean>("path_exists", { path }),
};
