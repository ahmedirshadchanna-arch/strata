import { useEffect, useRef, useState, type KeyboardEvent, type MouseEvent } from "react";
import { Icon, type IconName } from "./icons";
import { formatCount, formatDate, typeName } from "./paths";

export type Row = {
  key: string;
  name: string;
  isDir: boolean;
  size: number;
  packed: number | null;
  modified: number | null;
  method: string;
  encrypted: boolean;
  icon: IconName;
};

export type Column = "name" | "size" | "packed" | "type" | "modified" | "method";
export type Sort = { column: Column; down: boolean };

/** Must match the row height in styles.css; only visible rows are rendered. */
const ROW = 22;

export function sortRows(rows: Row[], { column, down }: Sort) {
  const value = (r: Row): string | number =>
    column === "name" ? r.name.toLowerCase()
    : column === "type" ? typeName(r.name, r.isDir)
    : column === "method" ? r.method
    : (r[column] ?? -1);
  return [...rows].sort((a, b) => {
    if (a.isDir !== b.isDir) return a.isDir ? -1 : 1;
    const x = value(a), y = value(b);
    const order = typeof x === "number" ? x - (y as number) : x.localeCompare(y as string, undefined, { numeric: true });
    return (down ? -order : order) || a.name.localeCompare(b.name);
  });
}

type Props = {
  rows: Row[];
  archive: boolean;
  showUp: boolean;
  selected: Set<string>;
  sort: Sort;
  onSort: (s: Sort) => void;
  onSelect: (keys: Set<string>) => void;
  onOpen: (row: Row) => void;
  onUp: () => void;
  onDelete: () => void;
  onMenu: (x: number, y: number) => void;
};

export function FileList({ rows, archive, showUp, selected, sort, onSort, onSelect, onOpen, onUp, onDelete, onMenu }: Props) {
  const box = useRef<HTMLDivElement>(null);
  const [scroll, setScroll] = useState({ top: 0, height: 600 });
  const [cursor, setCursor] = useState(0);
  const anchor = useRef(0);

  // A new folder starts at the top and takes keyboard focus.
  const first = rows[0]?.key;
  useEffect(() => {
    box.current?.scrollTo(0, 0);
    box.current?.focus();
    setCursor(0);
    anchor.current = 0;
  }, [first, rows.length]);

  useEffect(() => {
    const element = box.current!;
    const watch = new ResizeObserver(() => setScroll((s) => ({ ...s, height: element.clientHeight })));
    watch.observe(element);
    return () => watch.disconnect();
  }, []);

  const start = Math.max(0, Math.floor(scroll.top / ROW) - 10);
  const end = Math.min(rows.length, start + Math.ceil(scroll.height / ROW) + 20);

  const range = (a: number, b: number) => new Set(rows.slice(Math.min(a, b), Math.max(a, b) + 1).map((r) => r.key));

  const choose = (index: number, e: { ctrlKey: boolean; shiftKey: boolean }) => {
    setCursor(index);
    const key = rows[index].key;
    if (e.shiftKey) return onSelect(range(anchor.current, index));
    anchor.current = index;
    if (!e.ctrlKey) return onSelect(new Set([key]));
    const next = new Set(selected);
    if (!next.delete(key)) next.add(key);
    onSelect(next);
  };

  const keys = (e: KeyboardEvent) => {
    const move = (to: number) => {
      if (!rows.length) return;
      const index = Math.max(0, Math.min(rows.length - 1, to));
      choose(index, { ctrlKey: false, shiftKey: e.shiftKey });
      const element = box.current!;
      const y = index * ROW + (showUp ? ROW : 0);
      if (y < element.scrollTop) element.scrollTop = y;
      else if (y + 2 * ROW > element.scrollTop + element.clientHeight) element.scrollTop = y + 2 * ROW - element.clientHeight;
    };
    const page = Math.floor(scroll.height / ROW) - 2;
    if (e.key === "ArrowDown") move(selected.size ? cursor + 1 : 0);
    else if (e.key === "ArrowUp") move(cursor - 1);
    else if (e.key === "PageDown") move(cursor + page);
    else if (e.key === "PageUp") move(cursor - page);
    else if (e.key === "Home") move(0);
    else if (e.key === "End") move(rows.length - 1);
    else if (e.key === "Enter" && rows[cursor]) onOpen(rows[cursor]);
    else if (e.key === "Backspace") onUp();
    else if (e.key === "Delete") onDelete();
    else if (e.key === "Escape") onSelect(new Set());
    else if (e.key === "a" && e.ctrlKey) onSelect(new Set(rows.map((r) => r.key)));
    else if (e.key === " " && rows[cursor]) choose(cursor, { ctrlKey: true, shiftKey: false });
    else return;
    e.preventDefault();
  };

  const context = (e: MouseEvent, index: number) => {
    e.preventDefault();
    if (!selected.has(rows[index].key)) choose(index, { ctrlKey: false, shiftKey: false });
    onMenu(e.clientX, e.clientY);
  };

  const head = (column: Column, label: string, className = "") => (
    <th className={className} aria-sort={sort.column === column ? (sort.down ? "descending" : "ascending") : "none"}>
      <button tabIndex={-1} onClick={() => onSort({ column, down: sort.column === column && !sort.down })}>
        {label}
        {sort.column === column && <span>{sort.down ? "▾" : "▴"}</span>}
      </button>
    </th>
  );

  return (
    <div
      className="list"
      ref={box}
      tabIndex={0}
      onKeyDown={keys}
      onScroll={(e) => setScroll({ top: e.currentTarget.scrollTop, height: e.currentTarget.clientHeight })}
      onMouseDown={(e) => e.target === e.currentTarget && onSelect(new Set())}
    >
      <table>
        <thead>
          <tr>
            {head("name", "Name", "name")}
            {head("size", "Size", "number")}
            {archive && head("packed", "Packed", "number")}
            {head("type", "Type")}
            {head("modified", "Modified")}
            {archive && head("method", "Method")}
          </tr>
        </thead>
        <tbody>
          {showUp && (
            <tr onDoubleClick={onUp}>
              <td className="name" colSpan={archive ? 6 : 4}><Icon name="folder" /> ..</td>
            </tr>
          )}
          {start > 0 && <tr style={{ height: start * ROW }} />}
          {rows.slice(start, end).map((row, i) => (
            <tr
              key={row.key}
              className={selected.has(row.key) ? "selected" : ""}
              aria-selected={selected.has(row.key)}
              onMouseDown={(e) => e.button === 0 && choose(start + i, e)}
              onDoubleClick={() => onOpen(row)}
              onContextMenu={(e) => context(e, start + i)}
            >
              <td className="name" title={row.name}>
                <Icon name={row.icon} /> {row.name}
                {row.encrypted && !row.isDir ? " *" : ""}
              </td>
              <td className="number">{row.isDir && !row.size ? "" : formatCount(row.size)}</td>
              {archive && <td className="number">{row.packed === null ? "" : formatCount(row.packed)}</td>}
              <td>{typeName(row.name, row.isDir)}</td>
              <td>{formatDate(row.modified)}</td>
              {archive && <td>{row.method}</td>}
            </tr>
          ))}
          {end < rows.length && <tr style={{ height: (rows.length - end) * ROW }} />}
        </tbody>
      </table>
    </div>
  );
}
