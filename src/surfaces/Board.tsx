import { type PointerEvent, useEffect, useImperativeHandle, useLayoutEffect, useRef, useState, type Ref } from "react";
import { type HandleKey, type Point, fieldStyle, frame, handlesOf, hits, make, moved, tiny } from "../editor/annotations";
import { type Drawing, type Pen, type Size, type Stroke, acts, finished, followed, fresh, paint, penned, pulled, rotated, sized, started, stretched } from "../editor/board";
import type { Rect } from "../commands";
import { t } from "../i18n";

export type BoardHandle = {
  /** Gives the picked drawing another colour, size (1 to 3), turn or value, and nothing else. */
  restyle: (change: { color?: string; size?: number; turn?: number; value?: number }) => void;
};

type Draft = Pick<Drawing, "id" | "item" | "scale" | "pasted">;
/** `next`: what it gives so far, even when the page has not drawn it yet. `held`: by an arrow key, until its release. */
type Gesture = { next?: Draft } & ({ stroke: Stroke } | { grab: Point; one: Drawing; key?: HandleKey } | { held: true });

/**
 * The drawings over a film, or over a picture of it, and the hand that draws them. It keeps none: each change goes to
 * `onPut` as a finished drawing. `keys`: it can be used from the keyboard, where it may have it. `masks`: what the film
 * hides now, drawings included. `number`: what the next counter says.
 */
export function Board({ film, scale, pen, active, items, masks, picked, keys, full, number = 1, onPick, onPut, onRemove, onTyping, ref }: {
  film: Size; scale: number; pen: Pen; active: boolean; items: Drawing[]; masks?: Rect[]; picked?: number; keys?: boolean; full?: boolean; number?: number;
  onPick: (id?: number) => void; onPut: (one: Drawing) => void; onRemove: (id: number) => void; onTyping?: (on: boolean) => void; ref?: Ref<BoardHandle>;
}) {
  const sheet = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const field = useRef<HTMLTextAreaElement>(null);
  const gesture = useRef<Gesture>(null);
  /** What the hand is changing, not finished yet. */
  const [draft, setDraft] = useState<Draft>();
  const [typing, setTyping] = useState(false);
  const writing = useRef(false);
  const [width, setWidth] = useState(0);
  const [w, h] = film;
  /** Pixels of the page for one of the film. */
  const k = width / w;

  useLayoutEffect(() => {
    const measure = () => setWidth(sheet.current!.clientWidth);
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(sheet.current!);
    return () => observer.disconnect();
  }, []);

  useLayoutEffect(() => {
    const ctx = canvas.current!.getContext("2d")!;
    ctx.clearRect(0, 0, w, h);
    const live = draft && new OffscreenCanvas(w, h);
    if (draft && live) paint(live.getContext("2d")!, film, draft, typing);
    let placed = false;
    for (const one of items) {
      if (draft?.id === one.id && live) {
        ctx.drawImage(live, 0, 0);
        placed = true;
      } else ctx.drawImage(one.flat, one.at[0], one.at[1]);
    }
    if (live && !placed) ctx.drawImage(live, 0, 0);
    // The film shows it once it is finished: its place is enough until then.
    if (draft && acts(draft.item)) {
      const box = frame(draft.item, draft.scale);
      ctx.lineWidth = 2 * Math.max(1, draft.scale);
      for (const [color, dash] of [["#000", 0], ["#fff", 6 * ctx.lineWidth]] as const) {
        ctx.strokeStyle = color;
        ctx.setLineDash(dash ? [dash] : []);
        ctx.strokeRect(box.x, box.y, box.w, box.h);
      }
      ctx.setLineDash([]);
    }
    ctx.fillStyle = "#000";
    for (const [x, y, right, bottom] of masks ?? []) {
      const [left, top] = [Math.floor(x), Math.floor(y)];
      ctx.fillRect(left, top, Math.ceil(right) - left, Math.ceil(bottom) - top);
    }
  }, [items, masks, draft, typing, w, h]);

  // A press reads it again once it has applied what was typed.
  const following = useRef(number);
  useLayoutEffect(() => { following.current = number; }, [number]);
  const stop = () => {
    gesture.current = null;
    setDraft(undefined);
  };
  const put = (next: Draft) => {
    const done = finished(film, next);
    if (done) onPut(done);
    else if (items.some(({ id }) => id === next.id)) onRemove(next.id);
  };
  const endTyping = () => {
    // The field also loses the keyboard when it goes away: a text ends once.
    if (!writing.current) return;
    writing.current = false;
    setTyping(false);
    const text = draft?.item.text.trimEnd();
    stop();
    onTyping?.(false);
    if (draft && text) put({ ...draft, item: { ...draft.item, text } });
    else if (draft && items.some(({ id }) => id === draft.id)) onRemove(draft.id);
  };
  // The tools went away in the middle of a stroke: it is dropped, and a text is kept.
  useEffect(() => {
    if (active) return;
    if (typing) endTyping();
    else stop();
  }, [active]);
  useEffect(() => {
    if (!typing) return;
    const take = () => field.current?.focus();
    take();
    // The window can receive the keyboard after the field is there.
    window.addEventListener("focus", take);
    return () => window.removeEventListener("focus", take);
  }, [typing]);

  const one = items.find(({ id }) => id === picked);
  useImperativeHandle(ref, () => ({
    restyle: ({ color, size, turn, value }) => {
      if (!one || typing || !active) return;
      const { kind } = one.item;
      const usual = penned(kind, { ...pen, size: size ?? 2 });
      const settings = kind === "image" ? {} : { ...(color && usual.color && { color }), ...(size && usual.size && { size: usual.size }), ...(value !== undefined && { value }) };
      if (!turn && !Object.keys(settings).length) return;
      const item = { ...one.item, ...settings };
      put({ ...one, item: turn ? rotated(item, one.scale, turn) : item });
    },
  }), [one, typing, items, active]);

  const point = (e: PointerEvent): Point => {
    const box = sheet.current!.getBoundingClientRect();
    return { x: ((e.clientX - box.left) * w) / box.width, y: ((e.clientY - box.top) * h) / box.height };
  };
  const under = (p: Point) => {
    const all = items.filter(({ item, scale }) => hits(item, p, scale, 8 / k)).reverse();
    // What changes the film is under all that is drawn on it.
    return all.find(({ item }) => !acts(item)) ?? all[0];
  };
  const type = (next: Draft) => {
    onPick();
    setDraft(next);
    writing.current = true;
    setTyping(true);
    onTyping?.(true);
  };

  const down = (e: PointerEvent) => {
    if (!active || e.button !== 0) return;
    if (gesture.current) return up();
    // The press that ends a text only ends it.
    if (typing) return endTyping();
    const p = point(e);
    if (pen.tool === "select") {
      const found = under(p);
      onPick(found?.id);
      if (!found) return;
      gesture.current = { grab: p, one: found };
    } else {
      if (full) return;
      onPick();
      const id = fresh();
      const item = make(pen.tool, id, pen.color, penned(pen.tool, pen), p);
      if (pen.tool === "text") {
        // The rest of the click must not take the keyboard from the field.
        e.preventDefault();
        return type({ id, scale, item });
      }
      if (pen.tool === "count") return put({ id, scale, item: { ...item, value: following.current } });
      gesture.current = { stroke: started(item, p) };
    }
    sheet.current!.setPointerCapture(e.pointerId);
  };
  const move = (e: PointerEvent) => {
    const now = gesture.current;
    if (!now || "held" in now || !sheet.current!.hasPointerCapture(e.pointerId)) return;
    if ("stroke" in now) {
      // Every place the pointer went through, not only the last one of this frame.
      const all = e.nativeEvent.getCoalescedEvents?.() ?? [];
      for (const { clientX, clientY } of all.length ? all : [e]) now.stroke = followed(now.stroke, point({ clientX, clientY } as PointerEvent), e.shiftKey);
      now.next = { id: now.stroke.item.id, scale, item: now.stroke.item };
      return setDraft(now.next);
    }
    const p = point(e);
    const { grab, key } = now;
    // The press itself can apply a value typed for it.
    const one = items.find(({ id }) => id === now.one.id) ?? now.one;
    if (!now.next && Math.hypot(p.x - grab.x, p.y - grab.y) * k < 2) return;
    now.next = { ...one, item: key ? pulled(one.item, key, grab, p, e.shiftKey, one.scale) : moved(one.item, p.x - grab.x, p.y - grab.y) };
    setDraft(now.next);
  };
  const up = () => {
    if (!gesture.current) return;
    const done = gesture.current.next;
    stop();
    if (done && !tiny(done.item) && !(acts(done.item) && (done.item.x1 === done.item.x2 || done.item.y1 === done.item.y2))) put(done);
  };

  const press = (e: React.KeyboardEvent) => {
    if (e.key === "Escape" && gesture.current && !typing) {
      e.stopPropagation();
      return stop();
    }
    if (!keys || !one || typing || !active || e.target !== e.currentTarget) return;
    const [x, y] = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[e.key] ?? [0, 0];
    if (x || y) {
      e.preventDefault();
      const now = gesture.current;
      // One change for a held key, however long: at its release.
      if (now ? !("held" in now) : e.repeat) return;
      const step = w / 100;
      const from = now?.next ?? one;
      const next = { ...from, item: e.shiftKey ? stretched(from.item, x * step, y * step, from.scale) : moved(from.item, x * step, y * step) };
      gesture.current = { held: true, next };
      setDraft(next);
    } else if (gesture.current) {
      return;
    } else if (e.key === "Delete" || e.key === "Backspace") {
      e.preventDefault();
      onRemove(one.id);
    } else if (e.key === "Enter" && one.item.kind === "text") {
      e.preventDefault();
      type(one);
    }
  };

  const letGo = () => { if (gesture.current && "held" in gesture.current) up(); };
  const shown = draft && !typing && draft.id === one?.id ? draft : one;
  const box = shown && frame(shown.item, shown.scale);
  const handles = shown && box && active && !typing ? [
    ...handlesOf(shown.item, shown.scale, 22 / k),
    ...(sized(shown.item) ? [{ key: "se" as HandleKey, p: { x: box.x + box.w, y: box.y + box.h } }] : []),
  ] : [];
  return (
    <div ref={sheet} data-board tabIndex={keys ? 0 : undefined} role="application" aria-label={t("project.board")} aria-roledescription={keys ? t("project.boardKeys") : undefined}
      onKeyDown={press} onKeyUp={letGo} onBlur={letGo} onPointerDown={down} onPointerMove={move} onLostPointerCapture={up}
      onDoubleClick={() => { if (active && pen.tool === "select" && one?.item.kind === "text" && !typing) type(one); }}
      style={{ aspectRatio: `${w} / ${h}` }}
      className={`relative w-full touch-none outline-none select-none focus-visible:shadow-[0_0_0_2px_var(--gc-primary)] ${!active ? "" : pen.tool === "select" ? "cursor-default" : pen.tool === "text" ? "cursor-text" : "cursor-crosshair"}`}>
      <canvas ref={canvas} width={w} height={h} className="pointer-events-none absolute inset-0 size-full" />
      {handles.map(({ key, p }) => (
        <span key={key} data-handle={key} style={{ left: p.x * k, top: p.y * k }}
          className={`absolute size-3 -translate-1/2 rounded-full bg-white shadow-[0_0_0_2px_var(--gc-primary-h)] ${key === "rot" ? "cursor-grab" : "cursor-move"}`}
          onPointerDown={(e) => {
            if (e.button !== 0 || !one) return;
            e.stopPropagation();
            if (gesture.current) return up();
            gesture.current = { grab: point(e), one, key };
            sheet.current!.setPointerCapture(e.pointerId);
          }} />
      ))}
      {typing && draft && (
        <textarea ref={field} aria-label={t("editor.text")} value={draft.item.text} rows={1} spellCheck={false} style={fieldStyle(draft.item, draft.scale, k)}
          onPointerDown={(e) => e.stopPropagation()} onChange={(e) => setDraft({ ...draft, item: { ...draft.item, text: e.target.value } })}
          onKeyDown={(e) => {
            e.stopPropagation();
            if (e.key === "Escape" || (e.key === "Enter" && e.ctrlKey)) {
              e.preventDefault();
              endTyping();
              if (keys) sheet.current!.focus();
            }
          }}
          onBlur={endTyping} className="absolute resize-none overflow-hidden border-0 bg-transparent p-0 whitespace-pre outline-1 outline-(--gc-primary-h) [field-sizing:content]" />
      )}
    </div>
  );
}
