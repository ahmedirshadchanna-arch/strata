import { useState, type ReactNode } from "react";
import { open as pickFolder, save as pickSave } from "@tauri-apps/plugin-dialog";
import { api, type Job, type Preview, type Tick } from "./api";
import { baseName, dirName, formatDuration, formatSize, join, stem } from "./paths";

type ModalProps = {
  title: string;
  wide?: boolean;
  ok?: string;
  onSubmit?: () => void;
  onCancel: () => void;
  cancel?: string;
  children: ReactNode;
};

export function Modal({ title, wide, ok = "OK", onSubmit, onCancel, cancel = "Cancel", children }: ModalProps) {
  return (
    <div className="backdrop">
      <form
        className={wide ? "modal wide" : "modal"}
        role="dialog"
        aria-label={title}
        onKeyDown={(e) => e.key === "Escape" && onCancel()}
        onSubmit={(e) => (e.preventDefault(), onSubmit?.())}
      >
        <header>{title}</header>
        <div className="body">{children}</div>
        <footer>
          {onSubmit && <button type="submit" autoFocus>{ok}</button>}
          <button type="button" onClick={onCancel}>{cancel}</button>
        </footer>
      </form>
    </div>
  );
}

export function PasswordDialog({ title, wrong, onDone }: { title: string; wrong: boolean; onDone: (p: string | null) => void }) {
  const [password, setPassword] = useState("");
  return (
    <Modal title="Enter password" onSubmit={() => password && onDone(password)} onCancel={() => onDone(null)}>
      <label>
        Password for {title}
        <input type="password" autoFocus value={password} onChange={(e) => setPassword(e.target.value)} />
      </label>
      {wrong && <p className="error">That password did not work.</p>}
    </Modal>
  );
}

const FORMATS = [
  ["strata", "Strata"],
  ["7z", "7z"],
  ["zip", "ZIP"],
  ["tar.zst", "TAR.ZST"],
] as const;

export type AddRequest = { job: Extract<Job, { kind: "create" | "add" }>; test: boolean; archive: string };

export function AddDialog({ inputs, encrypt, onCancel, onDone }: {
  inputs: string[];
  encrypt: boolean;
  onCancel: () => void;
  onDone: (request: AddRequest) => void;
}) {
  const single = inputs.length === 1;
  const parent = dirName(inputs[0]);
  const [format, setFormat] = useState<string>("strata");
  const [name, setName] = useState(() => join(parent, (single ? stem(inputs[0]) : baseName(parent).replace(":", "") || "archive") + ".strata"));
  const [level, setLevel] = useState("normal");
  const [update, setUpdate] = useState("replace");
  const [recovery, setRecovery] = useState(3);
  const [test, setTest] = useState(false);
  const [password, setPassword] = useState("");
  const [repeat, setRepeat] = useState("");
  const [error, setError] = useState("");
  const [confirmed, setConfirmed] = useState("");
  const canEncrypt = format !== "tar.zst";
  const withExtension = (path: string, ext: string) => path.replace(/\.(strata|7z|zip|tar\.zst)$/i, "") + "." + ext;

  const changeFormat = (next: string) => {
    setFormat(next);
    setName((n) => withExtension(n, next));
    setError("");
  };

  const browse = async () => {
    const chosen = await pickSave({ defaultPath: name, filters: [{ name: format, extensions: [format === "tar.zst" ? "zst" : format] }] });
    if (chosen) setName(withExtension(chosen, format));
  };

  const submit = async () => {
    const output = name.toLowerCase().endsWith("." + format) ? name : `${name}.${format}`;
    if (canEncrypt && password !== repeat) return setError("The passwords do not match.");
    if (encrypt && !password) return setError("Enter a password to encrypt with.");
    const secret = canEncrypt && password ? password : null;
    const adding = format === "strata" && update === "add";
    const exists = await api.exists(output);
    if (exists && !adding && confirmed !== output) {
      setConfirmed(output);
      return setError(`${baseName(output)} already exists. Press OK again to replace it.`);
    }
    onDone({
      archive: output,
      test,
      job: exists && adding
        ? { kind: "add", archive: output, inputs, password: secret }
        : { kind: "create", output, inputs, password: secret, level, recovery: format === "strata" ? recovery : 0 },
    });
  };

  return (
    <Modal wide title={`Archive name and parameters: ${single ? baseName(inputs[0]) : `${inputs.length} items`}`} onSubmit={submit} onCancel={onCancel}>
      <label>
        Archive name
        <span className="row">
          <input value={name} onChange={(e) => (setName(e.target.value), setError(""))} required />
          <button type="button" onClick={browse}>Browse…</button>
        </span>
      </label>
      <div className="columns">
        <div>
          <fieldset>
            <legend>Archive format</legend>
            {FORMATS.map(([id, label]) => (
              <label key={id} className="check">
                <input type="radio" name="format" checked={format === id} onChange={() => changeFormat(id)} /> {label}
              </label>
            ))}
          </fieldset>
          <label>
            Compression method
            <select value={level} onChange={(e) => setLevel(e.target.value)}>
              <option value="fast">Fastest</option>
              <option value="normal">Normal</option>
              <option value="max">Best</option>
            </select>
          </label>
        </div>
        <div>
          <label>
            Update mode
            <select value={format === "strata" ? update : "replace"} disabled={format !== "strata"} onChange={(e) => setUpdate(e.target.value)}>
              <option value="replace">Create new archive</option>
              <option value="add">Add and replace files</option>
            </select>
          </label>
          <label>
            Recovery record, %
            <input type="number" min={0} max={30} value={format === "strata" ? recovery : 0} disabled={format !== "strata"} onChange={(e) => setRecovery(Math.max(0, Math.min(30, Math.round(Number(e.target.value)) || 0)))} />
          </label>
          <label>
            Password
            <input type="password" disabled={!canEncrypt} value={password} autoFocus={encrypt} onChange={(e) => (setPassword(e.target.value), setError(""))} />
          </label>
          <label>
            Repeat password
            <input type="password" disabled={!canEncrypt || !password} value={repeat} onChange={(e) => (setRepeat(e.target.value), setError(""))} />
          </label>
          <label className="check">
            <input type="checkbox" checked={test} onChange={(e) => setTest(e.target.checked)} /> Test archived files
          </label>
        </div>
      </div>
      {format === "zip" && password && <p className="note">ZIP encrypts file contents but not file names.</p>}
      {error && <p className="error">{error}</p>}
    </Modal>
  );
}

export function ExtractDialog({ destination, what, onCancel, onDone }: {
  destination: string;
  what: string;
  onCancel: () => void;
  onDone: (destination: string, conflict: string) => void;
}) {
  const [path, setPath] = useState(destination);
  const [conflict, setConflict] = useState("rename");
  const browse = async () => {
    const chosen = await pickFolder({ directory: true, defaultPath: dirName(path) });
    if (chosen) setPath(join(chosen, baseName(path)));
  };
  return (
    <Modal wide title={`Extraction path and options: ${what}`} onSubmit={() => path.trim() && onDone(path.trim(), conflict)} onCancel={onCancel}>
      <label>
        Destination path (created if it does not exist)
        <span className="row">
          <input value={path} onChange={(e) => setPath(e.target.value)} required />
          <button type="button" onClick={browse}>Browse…</button>
        </span>
      </label>
      <fieldset>
        <legend>If a file already exists</legend>
        {[["rename", "Keep both (rename the new one)"], ["overwrite", "Overwrite it"], ["skip", "Skip it"]].map(([id, label]) => (
          <label key={id} className="check">
            <input type="radio" name="conflict" checked={conflict === id} onChange={() => setConflict(id)} /> {label}
          </label>
        ))}
      </fieldset>
    </Modal>
  );
}

export function ProgressDialog({ title, tick, seconds }: { title: string; tick: Tick | null; seconds: number }) {
  const percent = tick?.total ? Math.min(100, Math.floor((tick.done * 100) / tick.total)) : null;
  const left = tick?.total && tick.speed ? (tick.total - tick.done) / tick.speed : NaN;
  return (
    <Modal title={percent === null ? title : `${percent}% ${title}`} onCancel={() => api.cancel()}>
      <p className="current">{tick?.current || "Preparing…"}</p>
      <progress value={percent ?? undefined} max={100} />
      <dl>
        <dt>Processed</dt><dd>{formatSize(tick?.done ?? 0)}{tick?.total ? ` of ${formatSize(tick.total)}` : ""}</dd>
        <dt>Speed</dt><dd>{formatSize(tick?.speed ?? 0)}/s</dd>
        <dt>Elapsed time</dt><dd>{formatDuration(seconds)}</dd>
        <dt>Time left</dt><dd>{formatDuration(left)}</dd>
      </dl>
      <div className="cores" title="CPU load per core" aria-label="CPU load per core">
        {tick?.cores.map((c, i) => <i key={i} style={{ height: `${Math.max(6, c)}%` }} />)}
      </div>
    </Modal>
  );
}

export function ViewDialog({ name, preview, onClose }: { name: string; preview: Preview; onClose: () => void }) {
  return (
    <Modal wide title={`View ${name}`} onCancel={onClose} cancel="Close">
      <div className="view" tabIndex={0} autoFocus>
        {preview.kind === "image" && <img src={preview.data} alt={name} />}
        {preview.kind === "text" && <pre>{preview.data}</pre>}
        {preview.kind === "binary" && <p>This is a binary file. Double-click it to open it with its program.</p>}
      </div>
      {preview.truncated && <p className="note">Only the start of the file is shown.</p>}
    </Modal>
  );
}
