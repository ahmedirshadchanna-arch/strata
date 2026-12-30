import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { open as pickFiles, save as pickSave } from "@tauri-apps/plugin-dialog";
import { api, type DirItem, type Job, type Listing, type Outcome, type Preview, type Tick } from "./api";
import { AddDialog, ExtractDialog, Modal, PasswordDialog, ProgressDialog, ViewDialog, type AddRequest } from "./Dialogs";
import { FileList, sortRows, type Row, type Sort } from "./FileList";
import { Icon, type IconName } from "./icons";
import { ContextMenu, MenuBar, type Item } from "./Menu";
import { baseName, dirName, extractFolder, formatCount, isArchive, isRunnable, join, stem } from "./paths";

type Location =
  | { kind: "disk"; path: string; items: DirItem[] }
  | { kind: "archive"; path: string; inner: string; password: string | null; listing: Listing };

type Dialog =
  | { kind: "add"; inputs: string[]; encrypt: boolean; then?: () => void }
  | { kind: "extract"; archives: string[]; selection: string[] | null; destination: string }
  | { kind: "password"; title: string; wrong: boolean; answer: (p: string | null) => void }
  | { kind: "view"; name: string; preview: Preview }
  | { kind: "confirm"; title: string; text: string; answer: (ok: boolean) => void }
  | { kind: "info"; lines: [string, string][] };

const trim = (p: string) => p.replace(/\\/g, "/").replace(/^\/+|\/+$/g, "");

/** Archives often omit folder entries, so folders are derived from file paths. */
function archiveRows(listing: Listing, inner: string, search: string): Row[] {
  const row = (key: string, name: string, isDir: boolean): Row => ({
    key, name, isDir, size: 0, packed: null, modified: null, method: "", encrypted: false,
    icon: isDir ? "folder" : isArchive(name) ? "archive" : "file",
  });
  const rows = new Map<string, Row>();
  const needle = search.trim().toLowerCase();
  const prefix = inner ? inner + "/" : "";
  for (const entry of listing.entries) {
    const path = trim(entry.path);
    let key: string;
    let name: string;
    let isDir = entry.is_dir;
    if (needle) {
      if (entry.is_dir || !path.toLowerCase().includes(needle)) continue;
      key = path;
      name = path;
    } else {
      if (!path.startsWith(prefix)) continue;
      const rest = path.slice(prefix.length);
      if (!rest) continue;
      const slash = rest.indexOf("/");
      name = slash < 0 ? rest : rest.slice(0, slash);
      key = prefix + name;
      if (slash >= 0) isDir = true;
    }
    const found = rows.get(key) ?? row(key, name, isDir);
    rows.set(key, found);
    found.size += entry.size;
    if (entry.packed !== null) found.packed = (found.packed ?? 0) + entry.packed;
    found.encrypted ||= entry.encrypted;
    if (path === key) {
      found.modified = entry.modified;
      found.method = found.isDir ? "" : entry.method;
    }
  }
  return [...rows.values()];
}

function diskRows(items: DirItem[], atDrives: boolean, search: string): Row[] {
  const needle = search.trim().toLowerCase();
  return items
    .filter((i) => i.name.toLowerCase().includes(needle))
    .map((i) => {
      const icon: IconName = atDrives ? "drive" : i.is_dir ? "folder" : isArchive(i.name) ? "archive" : "file";
      return { key: i.path, name: i.name, isDir: i.is_dir, size: i.size, packed: null, modified: i.modified, method: "", encrypted: false, icon };
    });
}

export function App() {
  const [location, setLocation] = useState<Location>({ kind: "disk", path: "", items: [] });
  const [selected, setSelected] = useState(new Set<string>());
  const [sort, setSort] = useState<Sort>({ column: "name", down: false });
  const [search, setSearch] = useState<string | null>(null);
  const [address, setAddress] = useState("");
  const [dialog, setDialog] = useState<Dialog | null>(null);
  const [menu, setMenu] = useState<{ x: number; y: number } | null>(null);
  const [working, setWorking] = useState<{ title: string; since: number } | null>(null);
  const [tick, setTick] = useState<Tick | null>(null);
  const [now, setNow] = useState(0);
  const [status, setStatus] = useState("");

  const archive = location.kind === "archive" ? location : null;
  const editable = !!archive?.listing.editable;
  const atDrives = location.kind === "disk" && !location.path;

  const rows = useMemo(
    () =>
      sortRows(
        location.kind === "disk"
          ? diskRows(location.items, !location.path, search ?? "")
          : archiveRows(location.listing, location.inner, search ?? ""),
        sort,
      ),
    [location, search, sort],
  );
  const chosen = useMemo(() => rows.filter((r) => selected.has(r.key)), [rows, selected]);
  const one = chosen.length === 1 ? chosen[0] : null;
  const chosenArchives = !archive ? chosen.filter((r) => !r.isDir && isArchive(r.name)).map((r) => r.key) : [];

  const ask = useCallback(
    <T,>(make: (answer: (value: T) => void) => Dialog) =>
      new Promise<T>((resolve) => setDialog(make((value) => (setDialog(null), resolve(value))))),
    [],
  );
  const confirm = (title: string, text: string) => ask<boolean>((answer) => ({ kind: "confirm", title, text, answer }));

  const askPassword = useCallback(
    (title: string, wrong: boolean) => ask<string | null>((answer) => ({ kind: "password", title, wrong, answer })),
    [ask],
  );

  // ------------------------------------------------------------ navigation

  const openFolder = useCallback(async (path: string, select?: string) => {
    try {
      const items = await api.listDir(path);
      setLocation({ kind: "disk", path, items });
      setSelected(new Set(select ? [select] : []));
      setSearch(null);
      return true;
    } catch (error) {
      setStatus(String(error));
      return false;
    }
  }, []);

  /** Reads an archive, prompting until the password works or the user gives up. */
  const openArchive = useCallback(
    async (path: string, password: string | null = null, inner = "") => {
      for (;;) {
        try {
          const listing = await api.open(path, password);
          setLocation({ kind: "archive", path, inner, password, listing });
          setSelected(new Set());
          setSearch(null);
          return true;
        } catch (error) {
          if (error !== "PASSWORD_REQUIRED" && error !== "BAD_PASSWORD") {
            setStatus(`${baseName(path)}: ${error}`);
            return false;
          }
          password = await askPassword(baseName(path), error === "BAD_PASSWORD");
          if (password === null) return false;
        }
      }
    },
    [askPassword],
  );

  const goInner = (inner: string, select?: string) => {
    if (!archive) return;
    setLocation({ ...archive, inner });
    setSelected(new Set(select ? [select] : []));
    setSearch(null);
  };

  const up = () => {
    if (archive) {
      if (archive.inner) goInner(archive.inner.split("/").slice(0, -1).join("/"), archive.inner);
      else void openFolder(dirName(archive.path), archive.path);
    } else if (location.path) {
      void openFolder(dirName(location.path), location.path.replace(/(?<!:)[\\/]+$/, ""));
    }
  };

  const refresh = async () => {
    if (archive) await openArchive(archive.path, archive.password, archive.inner);
    else await openFolder(location.path);
  };

  const fullAddress = archive
    ? [archive.path, ...(archive.inner ? archive.inner.split("/") : [])].join("\\")
    : location.path || "This PC";
  useEffect(() => setAddress(fullAddress), [fullAddress]);

  // ------------------------------------------------------------ jobs

  const run = useCallback(async (title: string, job: Job): Promise<Outcome | null> => {
    setTick(null);
    setNow(Date.now());
    setWorking({ title, since: Date.now() });
    try {
      const outcome = await api.run(job);
      if (outcome.message) setStatus(outcome.message);
      return outcome;
    } catch (error) {
      setStatus(
        error === "BAD_PASSWORD" ? "Wrong password."
        : error === "PASSWORD_REQUIRED" ? "This archive needs a password."
        : String(error),
      );
      return null;
    } finally {
      setWorking(null);
    }
  }, []);

  /** Runs a job on an archive, asking for its password only if it turns out to need one. */
  const runSecret = useCallback(
    async (title: string, name: string, make: (password: string | null) => Job, password: string | null) => {
      for (;;) {
        setTick(null);
        setNow(Date.now());
        setWorking({ title, since: Date.now() });
        try {
          const outcome = await api.run(make(password));
          if (outcome.message) setStatus(outcome.message);
          return outcome;
        } catch (error) {
          if (error !== "PASSWORD_REQUIRED" && error !== "BAD_PASSWORD") {
            setStatus(`${name}: ${error}`);
            return null;
          }
          setWorking(null);
          password = await askPassword(name, error === "BAD_PASSWORD");
          if (password === null) return null;
        } finally {
          setWorking(null);
        }
      }
    },
    [askPassword],
  );

  const extractAll = useCallback(
    async (archives: string[], destination: (a: string) => string, selection: string[] | null, conflict = "rename", password: string | null = null) => {
      let clean = true;
      for (const path of archives) {
        const outcome = await runSecret(
          `Extracting ${baseName(path)}`,
          baseName(path),
          (p) => ({ kind: "extract", archive: path, destination: destination(path), password: p, selection, conflict }),
          password,
        );
        if (!outcome || outcome.skipped) clean = false;
        if (!outcome) break;
      }
      return clean;
    },
    [runSecret],
  );

  // ------------------------------------------------------------ commands

  const askExtract = () => {
    const archives = archive ? [archive.path] : chosenArchives;
    if (!archives.length) return setStatus("Select an archive to extract.");
    setDialog({
      kind: "extract",
      archives,
      selection: archive && chosen.length ? chosen.map((r) => r.key) : null,
      destination: archives.length === 1 ? extractFolder(archives[0]) : location.path,
    });
  };

  const extractNow = async (toFolder: boolean) => {
    const archives = archive ? [archive.path] : chosenArchives;
    const selection = archive && chosen.length ? chosen.map((r) => r.key) : null;
    await extractAll(archives, toFolder ? extractFolder : dirName, selection, "rename", archive?.password ?? null);
    if (!archive) await refresh();
  };

  const add = async () => {
    if (archive) {
      if (!editable) return setStatus("Files can only be added to .strata archives.");
      const inputs = await pickFiles({ multiple: true, title: "Add files to archive" });
      if (inputs) await addToArchive(inputs);
    } else if (chosen.length && !atDrives) {
      setDialog({ kind: "add", inputs: chosen.map((r) => r.key), encrypt: false });
    } else {
      setStatus("Select the files or folders to add.");
    }
  };

  const addToArchive = async (inputs: string[]) => {
    if (!archive) return;
    const what = inputs.length === 1 ? baseName(inputs[0]) : `${inputs.length} items`;
    if (!(await confirm("Add to archive", `Add ${what} to ${baseName(archive.path)}? Files with the same name are replaced.`))) return;
    if (await run("Adding files", { kind: "add", archive: archive.path, inputs, password: archive.password })) await refresh();
  };

  const finishAdd = async ({ job, test, archive: output }: AddRequest, then?: () => void) => {
    setDialog(null);
    if (!(await run(`Creating ${baseName(output)}`, job))) return;
    const password = "password" in job ? job.password : null;
    if (test && !(await run(`Testing ${baseName(output)}`, { kind: "test", archive: output, password }))) return;
    if (then) then();
    else await openFolder(dirName(output), output);
  };

  const quickAdd = async (extension: string) => {
    const inputs = chosen.map((r) => r.key);
    const output = join(location.path, `${inputs.length === 1 ? stem(inputs[0]) : baseName(location.path).replace(":", "") || "archive"}.${extension}`);
    if ((await api.exists(output)) && !(await confirm("Replace archive", `${baseName(output)} already exists. Replace it?`))) return;
    await finishAdd({ test: false, archive: output, job: { kind: "create", output, inputs, password: null, level: "normal", recovery: extension === "strata" ? 3 : 0 } });
  };

  const test = async () => {
    const archives = archive ? [archive.path] : chosenArchives;
    if (!archives.length) return setStatus("Select an archive to test.");
    for (const path of archives) {
      const ok = await runSecret(`Testing ${baseName(path)}`, baseName(path), (p) => ({ kind: "test", archive: path, password: p }), archive?.password ?? null);
      if (!ok) return;
    }
    setStatus(`No errors found in ${archives.length === 1 ? baseName(archives[0]) : `${archives.length} archives`}.`);
  };

  const view = async () => {
    if (!one || one.isDir) return setStatus("Select one file to view.");
    if (!archive) return void api.openFile(one.key).catch((e) => setStatus(String(e)));
    const entry = archive.listing.entries.find((e) => trim(e.path) === one.key);
    if (!entry) return;
    try {
      const preview = await api.preview(archive.path, entry.path, entry.size, archive.password);
      setDialog({ kind: "view", name: one.name, preview });
    } catch (error) {
      setStatus(String(error));
    }
  };

  const open = async (row: Row) => {
    if (archive) {
      if (row.isDir) return goInner(row.key);
      const entry = archive.listing.entries.find((e) => trim(e.path) === row.key);
      if (!entry) return;
      if (isRunnable(row.name) && !(await confirm("Run file from archive", `${row.name} can run code on your computer. Open it only if you trust this archive.`))) return;
      const outcome = await run(`Opening ${row.name}`, { kind: "unpack", archive: archive.path, entry: entry.path, password: archive.password });
      if (outcome?.path) await api.openFile(outcome.path).catch((e) => setStatus(String(e)));
    } else if (row.isDir) {
      await openFolder(row.key);
    } else if (isArchive(row.name)) {
      await openArchive(row.key);
    } else {
      if (isRunnable(row.name) && !(await confirm("Run file", `Run ${row.name}?`))) return;
      await api.openFile(row.key).catch((e) => setStatus(String(e)));
    }
  };

  const remove = async () => {
    if (!chosen.length || atDrives) return;
    const what = chosen.length === 1 ? chosen[0].name : `${chosen.length} items`;
    if (archive) {
      if (!editable) return setStatus("Files can only be deleted from .strata archives.");
      if (!(await confirm("Delete from archive", `Permanently delete ${what} from ${baseName(archive.path)}?`))) return;
      if (await run("Deleting", { kind: "remove", archive: archive.path, names: chosen.map((r) => r.key), password: archive.password })) await refresh();
    } else {
      if (!(await confirm("Delete", `Move ${what} to the Recycle Bin?`))) return;
      try {
        await api.recycle(chosen.map((r) => r.key));
        setStatus(`Moved ${what} to the Recycle Bin.`);
      } catch (error) {
        setStatus(String(error));
      }
      await refresh();
    }
  };

  const repair = async () => {
    const source = archive?.path ?? chosenArchives[0];
    if (!source || !/\.strata$/i.test(source)) return setStatus("Select a .strata archive to repair.");
    const output = await pickSave({ defaultPath: source.replace(/\.strata$/i, ".repaired.strata"), filters: [{ name: "Strata", extensions: ["strata"] }] });
    if (output && (await run("Repairing", { kind: "repair", archive: source, output })) && !archive) await refresh();
  };

  const info = () => {
    if (!archive) return setStatus("Open an archive to see its information.");
    const files = archive.listing.entries.filter((e) => !e.is_dir);
    const size = files.reduce((n, e) => n + e.size, 0);
    const packed = files.every((e) => e.packed !== null) ? files.reduce((n, e) => n + (e.packed ?? 0), 0) : null;
    const lines: [string, string][] = [
      ["Archive", archive.path],
      ["Format", archive.listing.format],
      ["Files", formatCount(files.length)],
      ["Folders", formatCount(archive.listing.entries.length - files.length)],
      ["Total size", `${formatCount(size)} bytes`],
    ];
    if (packed !== null && size) lines.push(["Packed size", `${formatCount(packed)} bytes`], ["Ratio", `${Math.round((packed * 100) / size)}%`]);
    lines.push(["Encrypted", files.some((e) => e.encrypted) ? "Yes" : "No"]);
    setDialog({ kind: "info", lines });
  };

  const openDialog = async () => {
    const path = await pickFiles({ filters: [{ name: "Archives", extensions: ["strata", "zip", "7z", "rar", "tar", "zst", "gz", "xz", "tgz"] }] });
    if (path) await openArchive(path);
  };

  const goAddress = async () => {
    const path = address.trim();
    if (path === "This PC" || !path) await openFolder("");
    else if (isArchive(path)) await openArchive(path);
    else await openFolder(path);
  };

  const toggleFind = () => setSearch((s) => (s === null ? "" : null));
  const selectAll = () => setSelected(new Set(rows.map((r) => r.key)));

  // ------------------------------------------------------------ events

  useEffect(() => {
    const unlisten = listen<Tick>("progress", (e) => setTick(e.payload));
    return () => void unlisten.then((f) => f());
  }, []);

  useEffect(() => {
    if (!working) return;
    const timer = setInterval(() => setNow(Date.now()), 500);
    return () => clearInterval(timer);
  }, [working]);

  // Handlers below read the latest state through this ref.
  const busy = !!(working || dialog);
  const latest = { add, askExtract, test, view, refresh, addToArchive, openArchive, toggleFind, info, up, busy, archive: !!archive, editable };
  const current = useRef(latest);
  current.current = latest;

  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      const c = current.current;
      const commands: Record<string, () => unknown> = {
        "alt+a": c.add, "alt+e": c.askExtract, "alt+t": c.test, "alt+v": c.view, "alt+i": c.info,
        "alt+arrowup": c.up, f5: c.refresh, f3: c.toggleFind, "ctrl+f": c.toggleFind,
      };
      const command = commands[`${e.ctrlKey ? "ctrl+" : ""}${e.altKey ? "alt+" : ""}${e.key.toLowerCase()}`];
      if (command) {
        e.preventDefault();
        if (!c.busy) void command();
      }
    };
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  }, []);

  useEffect(() => {
    const unlisten = getCurrentWebview().onDragDropEvent((e) => {
      const c = current.current;
      if (e.payload.type !== "drop" || c.busy) return;
      const paths = e.payload.paths;
      if (!paths.length) return;
      if (c.archive) {
        if (c.editable) void c.addToArchive(paths);
        else setStatus("Files can only be added to .strata archives.");
      } else if (paths.length === 1 && isArchive(paths[0])) {
        void c.openArchive(paths[0]);
      } else {
        setDialog({ kind: "add", inputs: paths, encrypt: false });
      }
    });
    return () => void unlisten.then((f) => f());
  }, []);

  // The Explorer menu starts the app with a verb and paths.
  const launched = useRef(false);
  useEffect(() => {
    if (launched.current) return;
    launched.current = true;
    void (async () => {
      const { args, home } = await api.launchInfo();
      const verb = args[0]?.startsWith("--") ? args.shift() : undefined;
      const target = args[0];
      if (!target) return void openFolder(home);
      if (verb === "--compress" || verb === "--compress-encrypted") {
        await openFolder(dirName(target), target);
        setDialog({ kind: "add", inputs: args, encrypt: verb === "--compress-encrypted", then: () => void getCurrentWindow().close() });
      } else if (verb === "--extract-here" || verb === "--extract-to-folder") {
        await openFolder(dirName(target), target);
        const clean = await extractAll(args, verb === "--extract-here" ? dirName : extractFolder, null);
        // Nothing left to report: get out of the way, as WinRAR does.
        if (clean) await getCurrentWindow().close();
        else await openFolder(dirName(target), target);
      } else if (isArchive(target)) {
        if (!(await openArchive(target))) await openFolder(home);
      } else {
        await openFolder(target);
      }
    })();
  }, [openFolder, openArchive, extractAll]);

  // ------------------------------------------------------------ layout

  const canExtract = !!archive || chosenArchives.length > 0;
  const canDelete = chosen.length > 0 && !atDrives && (!archive || editable);

  const buttons: [string, IconName, () => void, boolean, string][] = [
    ["Add", "add", add, archive ? editable : chosen.length > 0 && !atDrives, "Add files to archive (Alt+A)"],
    ["Extract To", "extract", askExtract, canExtract, "Extract to a folder (Alt+E)"],
    ["Test", "test", test, canExtract, "Test archived files (Alt+T)"],
    ["View", "view", view, !!one && !one.isDir, "View file (Alt+V)"],
    ["Delete", "delete", remove, canDelete, "Delete (Del)"],
    ["Find", "find", toggleFind, true, "Find files (F3)"],
    ["Info", "info", info, !!archive, "Archive information (Alt+I)"],
    ["Repair", "repair", repair, !!archive || chosenArchives.length > 0, "Repair a damaged .strata archive"],
  ];

  const commands: Item[] = [
    { label: "Add files to archive", key: "Alt+A", run: add },
    { label: "Extract to a specified folder", key: "Alt+E", run: askExtract, disabled: !canExtract },
    { label: "Test archived files", key: "Alt+T", run: test, disabled: !canExtract },
    { label: "View file", key: "Alt+V", run: view, disabled: !one || one.isDir },
    { label: "Delete files", key: "Del", run: remove, disabled: !canDelete },
    { label: "Repair archive", run: repair },
  ];

  const menus: [string, Item[]][] = [
    ["File", [
      { label: "Open archive…", run: openDialog },
      { label: "Up one level", key: "Backspace", run: up, disabled: atDrives },
      { label: "This PC", run: () => void openFolder("") },
      { label: "Refresh", key: "F5", run: refresh },
      "-",
      { label: "Select all", key: "Ctrl+A", run: selectAll },
      "-",
      { label: "Exit", key: "Alt+F4", run: () => void getCurrentWindow().close() },
    ]],
    ["Commands", commands],
    ["Tools", [
      { label: "Find files", key: "F3", run: toggleFind },
      { label: "Archive information", key: "Alt+I", run: info, disabled: !archive },
    ]],
    ["Help", [{ label: "About Strata", run: () => setDialog({ kind: "info", lines: [["Strata", "0.1.0"], ["Creates", ".strata, .7z, .zip, .tar.zst"], ["Extracts", "also .rar, .tar.gz, .tar.xz"]] }) }]],
  ];

  const contextItems: Item[] = archive
    ? [
        { label: "Open", key: "Enter", bold: true, run: () => one && void open(one), disabled: !one },
        { label: "View", key: "Alt+V", run: view, disabled: !one || one.isDir },
        "-",
        { label: "Extract to a specified folder…", key: "Alt+E", run: askExtract },
        { label: "Extract here", run: () => void extractNow(false) },
        "-",
        { label: "Delete", key: "Del", run: remove, disabled: !editable },
      ]
    : [
        { label: "Open", key: "Enter", bold: true, run: () => one && void open(one), disabled: !one },
        "-",
        ...(chosenArchives.length
          ? ([
              { label: "Extract files…", key: "Alt+E", run: askExtract },
              { label: "Extract here", run: () => void extractNow(false) },
              { label: one ? `Extract to ${stem(one.name)}\\` : "Extract to separate folders", run: () => void extractNow(true) },
              { label: "Test archive", key: "Alt+T", run: test },
              "-",
            ] as Item[])
          : []),
        { label: "Add to archive…", key: "Alt+A", run: add, disabled: atDrives },
        { label: one ? `Add to "${stem(one.key)}.strata"` : "Add to .strata", run: () => void quickAdd("strata"), disabled: atDrives },
        { label: one ? `Add to "${stem(one.key)}.zip"` : "Add to .zip", run: () => void quickAdd("zip"), disabled: atDrives },
        "-",
        { label: "Delete", key: "Del", run: remove, disabled: atDrives },
      ];

  const chosenSize = chosen.reduce((n, r) => n + r.size, 0);
  const totalSize = rows.reduce((n, r) => n + r.size, 0);
  const summary = (list: Row[], size: number) => {
    const folders = list.filter((r) => r.isDir).length;
    return `${formatCount(size)} bytes in ${formatCount(list.length - folders)} files, ${formatCount(folders)} folders`;
  };

  return (
    <div className="app" onContextMenu={(e) => e.preventDefault()}>
      <MenuBar menus={menus} />
      <div className="toolbar">
        {buttons.map(([label, icon, action, enabled, title]) => (
          <button key={label} title={title} disabled={!enabled || !!working} onClick={action}>
            <Icon name={icon} size={32} />
            {label}
          </button>
        ))}
      </div>
      <div className="address">
        <button title="Up one level (Backspace)" aria-label="Up one level" onClick={up} disabled={atDrives}>
          <Icon name="up" />
        </button>
        <form onSubmit={(e) => (e.preventDefault(), void goAddress())}>
          <Icon name={archive ? "archive" : atDrives ? "drive" : "folder"} />
          <input aria-label="Current folder" value={address} spellCheck={false} onChange={(e) => setAddress(e.target.value)} onFocus={(e) => e.target.select()} />
        </form>
        {search !== null && (
          <input
            className="find"
            type="search"
            autoFocus
            placeholder={archive ? "Find in archive" : "Filter this folder"}
            value={search}
            onChange={(e) => (setSearch(e.target.value), setSelected(new Set()))}
            onKeyDown={(e) => e.key === "Escape" && setSearch(null)}
          />
        )}
      </div>

      <FileList
        rows={rows}
        archive={!!archive}
        showUp={!atDrives && !search}
        selected={selected}
        sort={sort}
        onSort={setSort}
        onSelect={setSelected}
        onOpen={(row) => void open(row)}
        onUp={up}
        onDelete={remove}
        onMenu={(x, y) => setMenu({ x, y })}
      />

      <div className="status">
        <span role="status">{status || (chosen.length ? `Selected ${summary(chosen, chosenSize)}` : "")}</span>
        <span>Total {summary(rows, totalSize)}</span>
      </div>

      {menu && <ContextMenu x={menu.x} y={menu.y} items={contextItems} onClose={() => setMenu(null)} />}

      {dialog?.kind === "add" && (
        <AddDialog inputs={dialog.inputs} encrypt={dialog.encrypt} onCancel={() => setDialog(null)} onDone={(request) => void finishAdd(request, dialog.then)} />
      )}
      {dialog?.kind === "extract" && (
        <ExtractDialog
          destination={dialog.destination}
          what={dialog.selection ? `${dialog.selection.length} selected` : dialog.archives.length === 1 ? baseName(dialog.archives[0]) : `${dialog.archives.length} archives`}
          onCancel={() => setDialog(null)}
          onDone={async (destination, conflict) => {
            const { archives, selection } = dialog;
            setDialog(null);
            const to = (a: string) => (archives.length > 1 ? join(destination, stem(a)) : destination);
            await extractAll(archives, to, selection, conflict, archive?.password ?? null);
            if (!archive) await openFolder(location.path);
          }}
        />
      )}
      {dialog?.kind === "password" && <PasswordDialog title={dialog.title} wrong={dialog.wrong} onDone={dialog.answer} />}
      {dialog?.kind === "view" && <ViewDialog name={dialog.name} preview={dialog.preview} onClose={() => setDialog(null)} />}
      {dialog?.kind === "confirm" && (
        <Modal title={dialog.title} ok="Yes" cancel="No" onSubmit={() => dialog.answer(true)} onCancel={() => dialog.answer(false)}>
          <p>{dialog.text}</p>
        </Modal>
      )}
      {dialog?.kind === "info" && (
        <Modal title="Information" cancel="Close" onCancel={() => setDialog(null)}>
          <dl>{dialog.lines.map(([k, v]) => [<dt key={k}>{k}</dt>, <dd key={k + "v"}>{v}</dd>])}</dl>
        </Modal>
      )}
      {working && now - working.since >= 300 && <ProgressDialog title={working.title} tick={tick} seconds={(now - working.since) / 1000} />}
    </div>
  );
}
