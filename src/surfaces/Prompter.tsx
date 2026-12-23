import { type ReactNode, useEffect, useRef, useState } from "react";
import { type RecordState, call } from "../commands";
import { CloseButton, icons } from "../components/icon";
import { useOn } from "../hooks";
import { t } from "../i18n";
import { appSettings } from "../settings";

/** The text the user reads during a take. It scrolls while the take films, and stays out of the film. */
export function Prompter() {
  const [text, setText] = useState("");
  const [state, setState] = useState<RecordState>();
  const [on, setOn] = useState(!matchMedia("(prefers-reduced-motion: reduce)").matches);
  /** What a button does, in place of the name of the window: the tip of a `title` would be filmed (`Filmed`). */
  const [hint, setHint] = useState<string>();
  const page = useRef<HTMLDivElement>(null);
  const { demo } = appSettings();
  const { prompterSize: size, prompterSpeed: speed } = demo;
  const line = Math.round(size * 1.5);

  useOn("record:state", setState);
  useEffect(() => {
    call("record_state").then(setState).catch(console.error);
    call("project_prompter", { text: null }).then(setText).catch(console.error);
  }, []);

  const running = on && !!state?.recording && !state.paused;
  useEffect(() => {
    const view = page.current;
    if (!running || !view) return;
    let frame: number;
    let before = performance.now();
    let at = view.scrollTop;
    const step = (now: number) => {
      // The wheel or the keyboard moved it: it goes on from there.
      if (Math.abs(view.scrollTop - at) > 1.5) at = view.scrollTop;
      at = Math.min(at + ((now - before) / 60000) * speed * line, view.scrollHeight - view.clientHeight);
      before = now;
      view.scrollTop = at;
      frame = requestAnimationFrame(step);
    };
    frame = requestAnimationFrame(step);
    return () => cancelAnimationFrame(frame);
  }, [running, speed, line]);

  const set = (change: Partial<typeof demo>) => {
    const settings = appSettings();
    call("settings_set", { settings: { ...settings, demo: { ...settings.demo, ...change } } }).catch(console.error);
  };
  const button = "grid h-7 min-w-7 shrink-0 place-items-center rounded-lg px-1 text-gc-ink-2 hover:bg-gc-fill-h hover:text-gc-ink disabled:pointer-events-none disabled:opacity-40";
  const act = (label: string, content: ReactNode, onClick: () => void, disabled = false) => (
    <button className={button} aria-label={label} disabled={disabled} onClick={onClick}>{content}</button>
  );
  const show = (event: { target: EventTarget }) => setHint((event.target as Element).closest("button")?.getAttribute("aria-label") ?? undefined);
  return (
    <section aria-label={t("project.prompter")} className="flex h-full flex-col rounded-2xl text-gc-ink shadow-[inset_0_0_0_1px_var(--gc-line-2)]"
      style={{ background: `color-mix(in srgb, var(--gc-bg) ${demo.prompterOpacity}%, transparent)` }}>
      <header data-tauri-drag-region onPointerOver={show} onPointerLeave={() => setHint(undefined)} onClickCapture={() => setHint(undefined)} onBlur={() => setHint(undefined)}
        onFocus={(event) => event.target.matches(":focus-visible") && show(event)} className="flex h-10 shrink-0 cursor-grab items-center gap-1 px-2 text-xs font-semibold">
        <span className="pointer-events-none mr-auto flex min-w-0 items-center gap-1 pl-1">{icons.grip} <span className="truncate">{hint ?? t("project.prompter")}</span></span>
        {act(t("project.prompterTop"), icons.restart, () => page.current?.scrollTo(0, 0))}
        {act(t(on ? "project.prompterHold" : "project.prompterRun"), on ? icons.pause : icons.play, () => setOn(!on))}
        {act(t("project.prompterSlower"), "−", () => set({ prompterSpeed: speed - 5 }), speed <= 5)}
        <span className="min-w-20 text-center tabular-nums">{t("project.prompterSpeed").replace("{n}", String(speed))}</span>
        {act(t("project.prompterFaster"), "+", () => set({ prompterSpeed: speed + 5 }), speed >= 120)}
        {act(t("project.prompterSmaller"), <span className="text-[11px]">A</span>, () => set({ prompterSize: size - 4 }), size <= 16)}
        {act(t("project.prompterLarger"), <span className="text-[17px]">A</span>, () => set({ prompterSize: size + 4 }), size >= 72)}
        <CloseButton />
      </header>
      <div ref={page} tabIndex={0} role="document" aria-label={t("project.prompterText")} className="min-h-0 flex-1 overflow-y-auto px-5 font-medium break-words whitespace-pre-wrap outline-none focus-visible:shadow-[inset_0_0_0_1.5px_var(--gc-primary)]"
        style={{ fontSize: size, lineHeight: `${line}px` }}>
        {text}
        {/* The last line can reach the top. */}
        <div aria-hidden className="h-[70%]" />
      </div>
    </section>
  );
}
