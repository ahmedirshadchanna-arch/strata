import { useEffect, useState } from "react";

export type Item = { label: string; key?: string; run: () => void; disabled?: boolean; bold?: boolean } | "-";

function Items({ items, close }: { items: Item[]; close: () => void }) {
  return (
    <>
      {items.map((item, i) =>
        item === "-" ? (
          <hr key={i} />
        ) : (
          <button key={i} role="menuitem" disabled={item.disabled} className={item.bold ? "bold" : ""} onClick={() => (close(), item.run())}>
            <span>{item.label}</span>
            <kbd>{item.key}</kbd>
          </button>
        ),
      )}
    </>
  );
}

export function MenuBar({ menus }: { menus: [string, Item[]][] }) {
  const [open, setOpen] = useState<string | null>(null);
  useDismiss(open !== null, () => setOpen(null));
  return (
    <nav className="menubar">
      {menus.map(([title, items]) => (
        <div key={title} onMouseDown={(e) => e.stopPropagation()}>
          <button
            className={open === title ? "open" : ""}
            aria-haspopup="menu"
            onClick={() => setOpen(open === title ? null : title)}
            onMouseEnter={() => open && setOpen(title)}
          >
            {title}
          </button>
          {open === title && (
            <div className="menu" role="menu">
              <Items items={items} close={() => setOpen(null)} />
            </div>
          )}
        </div>
      ))}
    </nav>
  );
}

export function ContextMenu({ x, y, items, onClose }: { x: number; y: number; items: Item[]; onClose: () => void }) {
  useDismiss(true, onClose);
  return (
    <div
      className="menu context"
      role="menu"
      onMouseDown={(e) => e.stopPropagation()}
      // Measured after mounting so the menu never leaves the window.
      ref={(el) => {
        if (!el) return;
        el.style.left = `${Math.max(0, Math.min(x, window.innerWidth - el.offsetWidth - 4))}px`;
        el.style.top = `${Math.max(0, Math.min(y, window.innerHeight - el.offsetHeight - 4))}px`;
      }}
    >
      <Items items={items} close={onClose} />
    </div>
  );
}

function useDismiss(active: boolean, close: () => void) {
  useEffect(() => {
    if (!active) return;
    const key = (e: KeyboardEvent) => e.key === "Escape" && close();
    window.addEventListener("mousedown", close);
    window.addEventListener("keydown", key);
    window.addEventListener("blur", close);
    return () => {
      window.removeEventListener("mousedown", close);
      window.removeEventListener("keydown", key);
      window.removeEventListener("blur", close);
    };
  });
}
