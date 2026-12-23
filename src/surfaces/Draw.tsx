import { useEffect, useRef, useState } from "react";
import { type DrawOrder, type RecordState, call, projectDrawing, projectPaste } from "../commands";
import { type Drawing, pastedOn, recordOf } from "../editor/board";
import { useOn } from "../hooks";
import { Board, type BoardHandle } from "./Board";

/** What was on screen after each change. Undo and redo walk through it. */
type Past = { all: Drawing[][]; at: number };
const NONE: Past = { all: [[]], at: 0 };

/**
 * The drawings over what a take films. This window is never in the film: the core keeps each drawing with the moment
 * it shows, and the film composes it once. The tools are in the control bar.
 */
export function Draw() {
  const [state, setState] = useState<RecordState>();
  const [past, setPast] = useState<Past>(NONE);
  const [picked, setPicked] = useState<number>();
  const board = state?.project?.board;
  const round = board?.round ?? 0;
  const layer = useRef<BoardHandle>(null);
  const items = past.all[past.at];

  useOn("record:state", setState);
  useEffect(() => void call("record_state").then(setState).catch(console.error), []);

  const now = useRef({ round, past });
  now.current = { round, past };
  /** What the film shows. */
  const good = useRef<Drawing[]>(NONE.all[0]);
  // One at a time, in the order they were made: the film dates them as they arrive.
  const queue = useRef(Promise.resolve());
  const tell = ({ all, at }: Past, picked: number | undefined, round: number) => {
    const shown = all[at];
    queue.current = queue.current.then(async () => {
      // Another take, or a change that was refused with the one before it.
      const over = () => now.current.round !== round || !now.current.past.all.includes(shown);
      if (over()) return;
      try {
        for (const one of shown) one.name ??= await projectDrawing(await recordOf(one));
        if (over()) return;
        const names = shown.map(({ name }) => name!);
        const past = [...new Set(now.current.past.all.flat().flatMap(({ name }) => name ?? []))];
        const state = { undo: at > 0, redo: at < all.length - 1, picked: picked !== undefined, any: names.length > 0 };
        await call("project_draw", { change: { show: { round, shown: names, past, state } } });
        good.current = shown;
      } catch (error) {
        console.error(error);
        // Told again, what the film already shows would be refused again.
        if (over() || shown === good.current) return;
        // The core said so. The screen goes back to what the film shows: a change that is refused leaves the drawing as it was.
        const { all, at } = now.current.past;
        const kept = all.indexOf(good.current);
        const back = kept < 0 ? { all: [good.current], at: 0 } : { all: at > kept ? all.slice(0, kept + 1) : all, at: kept };
        now.current = { round, past: back };
        setPast(back);
        setPicked(undefined);
      }
    });
  };
  useEffect(() => {
    if (round) tell(past, picked, round);
  }, [past, picked]);
  // Another take: nothing drawn before is in it.
  useEffect(() => {
    good.current = NONE.all[0];
    setPast(NONE);
    setPicked(undefined);
  }, [round]);

  const change = (next: Drawing[]) => setPast(({ all, at }) => {
    // ponytail: the pictures of 100 changes stay in memory; keep the records alone if a long take runs short of it.
    const before = all.slice(Math.max(0, at - 99), at + 1);
    return { all: [...before, next], at: before.length };
  });
  const put = (one: Drawing) => {
    const old = items.some(({ id }) => id === one.id);
    change(old ? items.map((other) => (other.id === one.id ? one : other)) : [...items, one]);
  };
  const remove = (id: number) => {
    change(items.filter((one) => one.id !== id));
    setPicked(undefined);
  };

  const paste = async () => {
    if (!board || board.full) return;
    const one = await pastedOn(board.film, await projectPaste());
    // Another take can have started meanwhile.
    if (!one || now.current.round !== board.round) return;
    const { all, at } = now.current.past;
    change([...all[at], one]);
    setPicked(one.id);
  };
  const obey = (order: DrawOrder) => {
    if (order === "undo" || order === "redo") {
      setPast(({ all, at }) => ({ all, at: Math.min(Math.max(at + (order === "undo" ? -1 : 1), 0), all.length - 1) }));
      setPicked(undefined);
    } else if (order === "clear") {
      if (items.length) change([]);
      setPicked(undefined);
    } else if (order === "delete") {
      if (picked !== undefined) remove(picked);
    } else paste().catch(console.error);
  };
  const latest = useRef(obey);
  latest.current = obey;
  useOn("draw:order", (order) => latest.current(order));

  const pen = board?.pen;
  const active = !!board?.active && !!state?.recording;
  const before = useRef(pen);
  useEffect(() => {
    const old = before.current;
    before.current = pen;
    if (!pen || !old || (old.color === pen.color && old.size === pen.size)) return;
    layer.current?.restyle(old.color === pen.color ? { size: pen.size } : { color: pen.color });
  }, [pen?.color, pen?.size]);
  useEffect(() => {
    if (!active || pen?.tool !== "select") setPicked(undefined);
  }, [active, pen?.tool]);

  if (!board?.film[0] || !pen) return null;
  return (
    // A barely visible ground, so that Windows gives the page the pointer everywhere.
    <div className={`h-full overflow-hidden ${active ? "bg-black/1 shadow-[inset_0_0_0_2px_var(--gc-primary)]" : ""}`}>
      <Board ref={layer} film={board.film} scale={board.film[0] / innerWidth} pen={pen} active={active} items={items} picked={picked} full={board.full}
        onPick={setPicked} onPut={put} onRemove={remove} onTyping={(on) => call("project_draw", { change: { keyboard: on } }).catch(console.error)} />
    </div>
  );
}
