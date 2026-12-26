import { Channel, convertFileSrc } from "@tauri-apps/api/core";
import { memo, useEffect, useEffectEvent, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent as KeyPress, type PointerEvent, type ReactNode } from "react";
import { call, type AudioTrack, type Clean, type PlayerEvent, type PlayerOrder, type ProjectAction, type ProjectChange, type ProjectView, type Span } from "../commands";
import { t, type Key } from "../i18n";
import { clamp } from "../editor/annotations";

import { Drawings } from "./Drawings";
import { PointerLook } from "./PointerLook";
import { around, cropOf, nearest, sourceAt } from "./framing";
import { Aim, aimAt, aimed, AIMS, aimSize, cropAt, insideKept, Items, keptSize, Lanes, Pauses, Reframing, stepAt, Suggestions, Waits, type Aiming, type Pick } from "./ProjectFraming";
import { icons } from "../components/icon";
import { applyTyped, button, field, Numeric, Time, type Searching } from "./ProjectFields";
import { ProjectBackdrop } from "./ProjectBackdrop";
import { GuideEntry, ProjectGuide } from "./ProjectGuide";
import { blank, lands, NoteEntry, NoteFiles, ProjectNote, type Packed } from "./ProjectNote";
import { ProjectProfile } from "./ProjectProfile";
import { Still } from "./ProjectPoster";
import { AddSounds, Cleaning, newClip, SoundsMoved, Voice } from "./ProjectSounds";
import { second, stamp } from "./projectTime";

let serial = 0;
const sequence = () => serial = Math.max(serial + 1, Date.now() * 1000);

export function hideTimeline(preview: string) {
  return call("project_player", { preview, id: sequence(), order: "stop" });
}

function trackName(track: AudioTrack, i: number) {
  if (track.role === "microphone") return t("record.mic");
  if (track.role === "system") return t("record.system");
  if (track.role === "mixed") return t("project.mix");
  return t("project.track").replace("{n}", String(i + 1));
}

/** The peaks of one track over the ruler. Without `url` it keeps them, or waits. Key it by all that changes them. */
const Wave = memo(function Wave({ url }: { url?: string }) {
  const [samples, setSamples] = useState<Uint8Array>();
  const [error,setError] = useState(false);
  useEffect(() => {
    if (!url || samples) return;
    const controller = new AbortController();
    fetch(url, { signal: controller.signal, cache: "no-store" }).then(async r => {
      if (!r.ok) throw Error();
      const bytes = new Uint8Array(await r.arrayBuffer());
      if (!controller.signal.aborted) { setSamples(bytes); setError(false); }
    }).catch(() => { if (!controller.signal.aborted) setError(true); });
    return () => controller.abort();
  }, [url]);
  if (error) return <span role="alert">{t("project.waveError")}</span>;
  return <svg aria-hidden className="h-7 w-full" viewBox="0 0 512 512" preserveAspectRatio="none">
    <path stroke="currentColor" d={samples && Array.from(samples, (n, i) => `M${i}.5 ${256 - n}v${n * 2}`).join("")} />
  </svg>;
});

/** The edit a search leads to, and how it is read in an answer: null says nothing, undefined that there is nothing to propose. */
type Found = { edit: ProjectChange; change: (view: ProjectView) => ProjectChange | null | undefined };

type Props = {
  view: ProjectView;
  poster: ReactNode;
  busy: boolean;
  closing: boolean;
  /** Drawings still on their way to the project: nothing else changes it, and their view stays until the last one. */
  saving: boolean;
  onSaving: (on: boolean) => void;
  /** A zoom or a mask is on the picture, and not in the project yet. */
  onAiming: (on: boolean) => void;
  /** So is a drawing, a voice or a field being filled in: nothing closes the window by itself. */
  onWorking: (on: boolean) => void;
  /** A drawing did not reach the project: whoever was leaving must see it. */
  onRefused: () => void;
  exporting: boolean;
  onExportGuide: (pdf: boolean) => void;
  onExportNote: (token: string) => void;
  change: (change: ProjectChange) => Promise<ProjectView | undefined>;
};

export function Timeline({ view, poster, busy, closing, saving, onSaving, onAiming, onWorking, onRefused, exporting, onExportGuide, onExportNote, change }: Props) {
  const { duration, cuts, splits, audio, undo, redo } = view.edit;
  const url = convertFileSrc("project-" + view.preview);
  const stage = useRef<HTMLDivElement>(null);
  const ruler = useRef<HTMLDivElement>(null);
  const [at, setAt] = useState(0);
  const [range, setRange] = useState({ start: 0, end: duration });
  const [snap, setSnap] = useState(true);
  const [loop, setLoop] = useState(false);
  const [zoom, setZoom] = useState(1);
  const [solo, setSolo] = useState<number>();
  /** The voices play as they were recorded, to compare. */
  const [original, setOriginal] = useState(false);
  const [join, setJoin] = useState<number>();
  const [restore, setRestore] = useState(0);
  const [play, setPlay] = useState<{ start: number; running: boolean; late?: boolean }>();
  const [failed, setFailed] = useState(false);
  const [error, setError] = useState(false);
  /** The last copy of a picture. Its success is only said beside that picture, a failure until the next move. */
  const [copied, setCopied] = useState<{ preview: string | null; at: number; state: "running" | "done" | "failed" }>();
  const [track, setTrack] = useState(0);
  /** The last search through the take, said until the next edit, beside what asked for it. `found` waits for its turn to become one. */
  const [search, setSearch] = useState<{ of: string; preview: string | null; state: NonNullable<Searching["state"]>; found?: Found }>();
  const levels = useRef(new Map<number, number>());
  const [dragOrigin, setDragOrigin] = useState<number>();
  const [pick, setPick] = useState<Pick>();
  /** A field has the focus: what is typed there is not applied yet. */
  const [typing, setTyping] = useState(false);
  const [aiming, setAiming] = useState<Aiming>();
  useLayoutEffect(() => {
    onAiming(!!aiming);
    return () => onAiming(false);
  }, [!!aiming]);
  const [drawing, setDrawing] = useState(false);
  /** The surroundings of the film are being chosen. */
  const [dressing, setDressing] = useState(false);
  /** The guide is open: the picture is that of the step at the position of the ruler. */
  const [guiding, setGuiding] = useState(false);
  /** A note has the panel, over the film that still plays. It stays until the window closes, and the project never has it. */
  const [noting, setNoting] = useState(false);
  const [note, setNote] = useState(blank);
  /** Its files, for the film they were made from: any edit of it asks for them again. */
  const [packed, setPacked] = useState<Packed>();
  const checking = noting && packed?.preview === view.preview;
  /** One of those has the panel to itself, and something else than the film shows. */
  const covered = drawing || dressing || guiding || checking;
  /** Where a voice being recorded starts. */
  const [voice, setVoice] = useState<number>();
  const working = !!aiming || covered || noting || voice !== undefined || typing;
  useLayoutEffect(() => {
    onWorking(working);
    return () => onWorking(false);
  }, [working]);
  const [said, setSaid] = useState<Key>();
  /** When the film started for that voice, on the clock of the player in units of 100 ns. */
  const since = useRef<number>(undefined);
  /** While the pointer drags the ruler, `at` follows it in protected stills; they stay until the exact picture covers them. */
  const [scrub, setScrub] = useState<{ at?: number; drawn: boolean }>();
  /** The last target of the drag or of the held key, and whether the film is already there. */
  const dragged = useRef<{ time: number; done: boolean; key?: string }>(null);
  /** The arrow held since its first press, until an edit ends that move. */
  const held = useRef<string>(null);
  /** Where the ruler was pressed, or a step of the guide chosen, since the last edit began: the head stays there. */
  const pressed = useRef<number>(null);
  // Anything drawn over the film needs the native surface hidden.
  const hidden = closing || !!aiming || covered;
  const selected = audio[track];
  const stop = useRef(() => {});
  const size = Math.max(1, Math.round(Math.min(duration, second * 30) / zoom));
  const left = dragOrigin ?? Math.min(Math.floor(at / size) * size, duration - size);
  const right = left + size;
  const position = (time: number) => `${100 * (time - left) / size}%`;
  const visible = (time: number) => left <= time && time <= right;
  const wave = useMemo(sequence, [left, right, url]);
  // Not the steps of a ramp, which nobody chose.
  const limits = view.edit.speeds.flatMap(([span]) => span ? [span.start, span.end] : []);
  const points = [0, ...cuts.map(([time]) => time), ...limits, ...splits, duration].sort((a,b) => a-b);
  // Those of a removed passage have no place in the film, and come back with it.
  const marks = view.edit.marks.flatMap((time, index) => time === null ? [] : [{ time, index }]);
  const marked = marks.find(({ time }) => time === at);
  // A zoom whose whole passage is removed still holds its place, at the join.
  const placed = view.edit.zooms.map(([span, zoom]) => {
    const [time = 0] = cuts.find(([, c]) => c.start <= zoom.span.start && zoom.span.start < c.end) ?? [];
    return span ?? { start: time, end: time };
  });
  const beside = marked && around(placed, marked.time, duration, second);
  const aim = (next: Aiming) => { setError(false); setAiming(next); };
  const seeSuggested = (index: number) => {
    const [span, zoom, time] = view.edit.suggestions[index];
    seek(time);
    aim(aimAt(view.edit, view.size, "zoom", null, span, zoom));
  };
  const stepped = view.edit.guide?.steps.findIndex(({ shown }) => shown === at) ?? -1;
  const still = (kind: "still" | "part" | "bare" | "frame") => (time: number) => {
    // The end of the film is a place on the ruler, one tick after its last picture.
    const shown = Math.min(time, duration - 1);
    return `${url}/${kind}/${sequence()}/${shown}/${shown + 1}/mix`;
  };
  const seek = (time: number, running = false, late = false) => {
    stop.current();
    dragged.current = null;
    setFailed(false);
    setScrub(undefined);
    setCopied(now => now?.state === "failed" ? undefined : now);
    setAt(time);
    setPlay({ start: time, running, late });
  };
  // An edit or an operation ends the move under way, and the head stays where it is.
  const release = useEffectEvent(() => {
    const last = dragged.current;
    if (last && !last.done) seek(last.time);
    dragged.current = held.current = null;
    setDragOrigin(undefined);
  });
  useLayoutEffect(() => release(), [view.edit, busy, closing]);
  const toggle = () => {
    if (play?.running) seek(at);
    else seek(loop && (at < range.start || at >= range.end) ? range.start : at === duration ? 0 : at, true);
  };
  const told = copied?.state === "failed" || (copied?.at === at && copied.preview === view.preview) ? copied.state : undefined;
  const copy = async () => {
    // What is copied stays in sight. The end of the film shows its last picture.
    if (play?.running) seek(at);
    const picture = { preview: view.preview, at };
    setCopied({ ...picture, state: "running" });
    try {
      await call("project_document", { action: { copy: { preview: view.preview!, at: Math.min(at, duration - 1) } } });
      setCopied({ ...picture, state: "done" });
    } catch (error) {
      console.error(error);
      setCopied({ ...picture, state: "failed" });
    }
  };
  /** From a second before, at the speed it has now. A loop would never reach what follows its passage. */
  const watch = (span: Span) => {
    setRange(span);
    seek(Math.max(0, span.start - second), true);
  };
  const see = (span: Span) => {
    setPick(undefined);
    watch(span);
  };
  const find = async (of: string, action: ProjectAction, change: Found["change"]) => {
    const { preview } = view;
    // An edit made meanwhile ends it: the take may not have the same waits any more.
    const end = (next?: Omit<NonNullable<typeof search>, "of" | "preview">) => setSearch(now => now?.preview === preview ? next && { of, preview, ...next } : now);
    setSearch({ of, preview, state: "running" });
    try {
      const next = await call("project_document", { action });
      const made = next && change(next);
      end(made ? { state: "running", found: { edit: made, change } } : made === undefined ? { state: "none" } : undefined);
    } catch (error) {
      const ended = error === "cancelled" || error === "expired project";
      const unheard = error === "no voice";
      if (!ended && !unheard) console.error(error);
      end(ended ? undefined : { state: unheard ? "unheard" : "failed" });
    }
  };
  const searched = search?.preview === view.preview ? search : undefined;
  const heard = [selected && JSON.stringify({ track: selected.stream }), pick?.lane === "sound" && JSON.stringify({ sound: pick.index })];
  /** Another voice was chosen while one is listened to: the waits, always there, say it and stop it. */
  const away = searched?.state === "running" && !["waits", "pauses", ...heard].includes(searched.of);
  const searching = (of: string, action: ProjectAction, change: Found["change"]): Searching => ({
    state: searched?.of === of || away && of === "waits" ? searched?.state : undefined, running: searched?.state === "running",
    ...away && of === "waits" && { says: { running: "project.cleanRunning" } },
    onFind: () => void find(of, action, change), onStop: () => void call("project_document", { action: "cancelSearch" }),
  });
  /** What is heard in a voice, and the edit that keeps it. */
  const cleaning = (voice: { track: number } | { sound: number }, change: (clean: Clean | null) => ProjectChange) => ({
    ...searching(JSON.stringify(voice), { measureVoice: { preview: view.preview!, voice } }, ({ measured }) =>
      !measured ? null : measured.noise.length || measured.percent !== 100 ? change(measured) : undefined),
    onChange: (clean: Clean | null) => void edit(change(clean)),
  });
  const spoken = pick?.lane === "sound" ? view.edit.sounds[pick.index] : undefined;
  const cleaned = [...audio, ...view.edit.sounds.map(([, clip]) => clip)].some(({ clean }) => clean);
  const raw = original && cleaned;
  const clock = useRef<AudioContext | null>(null);
  useEffect(() => () => { void clock.current?.close(); }, []);
  const looping = loop && voice === undefined;
  const limit = looping && play?.running ? range.end : duration;
  const pauseForLayout = useEffectEvent(() => {
    if (play && !busy && !hidden) seek(at);
  });
  useEffect(() => {
    document.addEventListener("visibilitychange", pauseForLayout);
    return () => document.removeEventListener("visibilitychange", pauseForLayout);
  }, []);

  useLayoutEffect(() => {
    if (hidden && play?.running) setPlay({ start: at, running: false });
    if (!play || hidden || busy || document.hidden || !stage.current) return;
    let active = true;
    const id = sequence();
    const rate = 48000;
    const padding = 1024;
    const lead = audio.length || view.edit.pointer?.click || view.edit.sounds.length ? padding / rate : 0;
    const context = play.running && lead
      ? clock.current ??= new AudioContext({ sampleRate: rate, latencyHint: "interactive" })
      : null;
    const preview = view.preview!;
    const send = (order: PlayerOrder, events?: Channel<PlayerEvent>) => call("project_player", { preview, id, order, events });
    // The speakers would come back in the microphone.
    const output = context && new GainNode(context, { gain: voice === undefined ? 1 : 0 });
    output?.connect(context!.destination);
    const sources = new Set<AudioBufferSourceNode>();
    const finished = new Set<AudioBufferSourceNode>();
    const releaseFinished = () => {
      for (const source of finished) source.disconnect();
      finished.clear();
    };
    const controller = new AbortController();
    let frame = 0;
    let timer = 0;
    const interrupted = () => { if (context?.state !== "running") fail(); };
    const halt = () => {
      if (!active) return;
      active = false;
      void send("stop").catch(() => {
        // A newer seek owns the surface once its effect has started.
        if (stop.current === halt) { setScrub(undefined); setFailed(true); }
      });
      controller.abort();
      context?.removeEventListener("statechange", interrupted);
      cancelAnimationFrame(frame);
      clearTimeout(timer);
      for (const source of sources) { source.onended = null; source.stop(); source.disconnect(); }
      sources.clear();
      releaseFinished();
      output?.disconnect();
      observer.disconnect();
    };
    stop.current = halt;
    const fail = () => {
      if (active) { halt(); setScrub(undefined); setFailed(true); setPlay(undefined); }
    };
    const area = () => {
      const box = stage.current!.getBoundingClientRect();
      const [w, h] = view.edit.film;
      const scale = Math.min(box.width / w, box.height / h);
      // Windows paces pictures best once the surface has its own display
      // plane. Below about 75,000 physical pixels it is composed instead.
      // Widen a small film with black, in the stage.
      const enough = 80_000 / devicePixelRatio ** 2;
      const width = Math.max(w * scale, Math.min(box.width, enough / (h * scale)));
      const height = Math.max(h * scale, Math.min(box.height, enough / width));
      return [box.x + (box.width - width) / 2, box.y + (box.height - height) / 2,
        width, height].map(n => Math.round(n * devicePixelRatio));
    };
    const rect = area();
    const checkArea = () => {
      if (active && area().some((n, i) => n !== rect[i])) {
        pauseForLayout();
      }
    };
    const observer = new ResizeObserver(checkArea);
    observer.observe(stage.current);
    const { signal } = controller;
    window.addEventListener("resize", checkArea, { signal });
    window.addEventListener("scroll", checkArea, { signal, capture: true });
    const load = (start: number, before?: Promise<unknown>) => {
      const repeat = looping && play.running && start === range.start && limit - start <= second;
      // After a wait, that portion is ready at the size it was asked for.
      const size = start === play.start && !repeat && !play.late ? second / 5 : second / 2;
      // Fold a short loop tail into this clip so that the next request
      // has at least the initial buffering interval to prepare the return.
      const end = repeat || (looping && play.running && limit - start <= size + second / 5)
        ? limit : Math.min(start + size, limit);
      const address = `${url}/play/${id}/${start}/${end}/${solo ?? "mix"}${raw ? "-raw" : ""}`;
      const request = () => fetch(address, { cache: "no-store", signal: controller.signal });
      const ready = (before ? before.then(request) : request()).then(r => {
        if (!r.ok) throw Error();
        return r;
      });
      ready.catch(() => {}); // Reported where it is awaited.
      return { start, end, ready, repeat, last: !looping && end === limit };
    };
    const sound = async (response: Response) => {
      const bytes = await response.arrayBuffer();
      return context ? context.decodeAudioData(bytes) : null;
    };
    const queue = ({ start, end, repeat, last }: ReturnType<typeof load>) => send({ clip: { start, end, repeat, last } });
    const run = async () => {
      const resumed = context?.resume();
      let part = load(Math.min(play.start, duration - 1));
      const [response] = await Promise.all([part.ready, resumed]);
      if (!active) return;
      let primed!: () => void;
      const buffered = new Promise<void>(resolve => { primed = resolve; });
      const events = new Channel<PlayerEvent>();
      const picture = new Promise<number>(ready => {
        events.onmessage = event => {
          if (!active) return;
          if (event.startsWith("ready:")) ready(Number(event.slice(6)));
          else if (event === "buffered") primed();
          else if (event === "ended") seek(limit);
          else fail();
        };
      });
      // The protected clip is cached. Calibrate the surface while Web
      // Audio decodes it, without competing with another video encode.
      try {
        await send({ arm: { rect, listen: { solo, raw }, running: play.running } }, events);
      } catch {
        // A rejected invocation may never construct the Rust channel
        // whose Drop normally unregisters this callback.
        const { __TAURI_INTERNALS__ } = window as Window & {
          __TAURI_INTERNALS__?: { unregisterCallback(id: number): void };
        };
        __TAURI_INTERNALS__?.unregisterCallback(events.id);
        throw Error();
      }
      if (!active) return;
      const [first] = await Promise.all([sound(response), queue(part)]);
      if (!active || !play.running) return;
      const following = (part: ReturnType<typeof load> | null) => !part || part.repeat || part.last ? null
        : load(part.end === limit ? range.start : part.end, part.ready);
      // Let the first image reach the display before starting a competing
      // encode. Playback itself needs both portions to be ready.
      const fps = await picture;
      if (!active) return;
      let next = following(part);
      // A protected portion over a cut can take as long to compose as it
      // lasts. Prepare one more ahead, after `next`, to absorb it.
      let later = following(next);
      const secondBuffer = next && await sound(await next.ready);
      if (!active) return;
      if (next) await queue(next);
      if (!part.last) await buffered;
      if (!active) return;
      if (!(fps >= 1 && fps <= 120)) throw Error();
      context?.addEventListener("statechange", interrupted);
      let covered = Infinity;
      const schedule = (data: AudioBuffer | null, { start, end, repeat, last }: typeof part, when: number) => {
        covered = repeat || last ? Infinity : when + (end - start) / second;
        if (!context || !data) return;
        const samples = Math.floor(end * rate / second) - Math.floor(start * rate / second);
        if (!samples) return;
        if (data.length < samples + padding) throw Error();
        // Avoid changing the graph in the quantum containing a join.
        // Reclaim finished nodes with the next graph update or on stop.
        releaseFinished();
        const source = context.createBufferSource();
        sources.add(source);
        source.connect(output!);
        source.onended = () => { sources.delete(source); finished.add(source); };
        if (repeat) {
          // Loop only the kept samples. Match their period to the exact
          // tick span, including the fraction left over at the sample edge.
          const kept = context.createBuffer(data.numberOfChannels, samples, rate);
          for (let channel = 0; channel < data.numberOfChannels; channel++) {
            data.copyFromChannel(kept.getChannelData(channel), channel, padding);
          }
          source.buffer = kept;
          source.loop = true;
          source.playbackRate.value = samples * second / ((end - start) * rate);
          source.start(when, 0);
        } else {
          source.buffer = data;
          source.start(when, lead, samples / rate);
        }
      };
      // Map the shortest round-trip midpoint to the performance counter.
      // Keep all following boundaries relative to this one audio sample.
      let best = Infinity, offset = 0, hz = 0;
      for (let i = 0; i < 4; i++) {
        const a = performance.now();
        const [tick, frequency] = await send("clock");
        const b = performance.now();
        if (b - a <= best) {
          best = b - a;
          hz = frequency;
          offset = tick - (a + b) * hz / 2000;
        }
      }
      if (!active || best > 8) throw Error();
      const before = performance.now();
      const block = 128;
      const preroll = 12 * block;
      const initialSample = Math.round((context?.currentTime ?? before / 1000) * rate);
      const sample = initialSample + preroll;
      const sampleTime = (ticks: number) => {
        const index = sample + Math.floor((play.start + ticks) * rate / second) - Math.floor(play.start * rate / second);
        const time = index / rate;
        // A start even a fraction below the intended sample makes Web
        // Audio interpolate it with its neighbour. Round toward the sample.
        return time * rate < index ? time + time * Number.EPSILON : time;
      };
      const when = sampleTime(0);
      const midpoint = (before + performance.now()) / 2;
      const local = context ? midpoint + preroll * 1000 / rate : when * 1000;
      if (context && context.state !== "running") throw Error();
      const advance = context ? 4 : 0;
      const origin = Math.round(offset + (local - advance) * hz / 1000);
      schedule(first, part, when);
      if (next) schedule(secondBuffer ?? null, next, sampleTime(part.end - part.start));
      since.current = Math.round(origin * second / hz);
      await send({ start: origin });
      if (!active) return;
      const now = () => context?.currentTime ?? performance.now() / 1000;
      let adrift: number | undefined;
      // A very fast passage can take longer to compose than it lasts: the film waits for it, then goes on from there.
      const late = () => seek(part.end === limit ? range.start : part.end, true, true);
      const follow = () => {
        if (!active) return;
        const audioTime = now();
        const time = performance.now();
        const seconds = audioTime - when;
        // currentTime advances by whole device buffers, so one reading can be
        // tens of ms off while the sound is fine. Only a gap that lasts means
        // the sound left the original mapping. 40 ms stays unnoticeable.
        if (!context || Math.abs(seconds * 1000 - (time - local)) <= 40) adrift = undefined;
        else adrift ??= time;
        // The next portion must be scheduled before the sound runs out.
        if (audioTime >= covered && (!context || context.state === "running")) {
          // The loop below goes on with it as soon as it comes, unless the native surface would give up first:
          // 2 s after its last picture, which can have been there for all of a portion.
          if (audioTime - covered >= 1) return late();
          frame = requestAnimationFrame(follow);
          return;
        }
        if ((context && context.state !== "running") || (adrift !== undefined && time - adrift >= 250)) {
          fail();
          return;
        }
        // Keep the last trusted ruler position while the clock is off.
        if (adrift === undefined) {
          const at = play.start + Math.max(0, Math.round(seconds * second));
          setAt(looping && at >= limit ? range.start + (at - limit) % (limit - range.start) : Math.min(limit, at));
        }
        frame = requestAnimationFrame(follow);
      };
      follow();
      let ticks = 0;
      while (active && next) {
        ticks += part.end - part.start;
        const until = sampleTime(ticks);
        part = next;
        while (active && now() < until) {
          await new Promise<void>(resolve => { timer = window.setTimeout(resolve, Math.max(1, (until - now()) * 1000)); });
        }
        if (!active) return;
        next = later;
        if (!next) break;
        later = following(next);
        const buffer = await sound(await next.ready);
        if (!active) return;
        const boundary = sampleTime(ticks + part.end - part.start);
        await queue(next);
        if (!active) return;
        if (now() >= boundary) return late();
        if (context) {
          // Changing the graph while the renderer advances its clock can
          // leave a worklet one block behind. Yield between reads so Pause
          // stays responsive and reconnect just after an observed advance.
          const current = context.currentTime;
          const deadline = performance.now() + (boundary - current) * 1000;
          const channel = new MessageChannel();
          await new Promise<void>(resolve => {
            channel.port1.onmessage = () => {
              if (!active || context.currentTime > current || performance.now() >= deadline) resolve();
              else channel.port2.postMessage(null);
            };
            channel.port2.postMessage(null);
          });
          channel.port1.close();
          channel.port2.close();
          if (!active) return;
          if (context.currentTime <= current) throw Error();
          if (context.currentTime >= boundary) return late();
        }
        schedule(buffer, next, boundary);
      }
    };
    void run().catch(fail);
    return halt;
    // Only a running loop reads the start of the range.
  }, [url, play, solo, raw, limit, hidden, busy, looping, looping && play?.running ? range.start : 0]);

  const edit = async (action: ProjectChange, target = at) => {
    stop.current();
    pressed.current = null;
    setPlay(undefined);
    // While drawings follow one another, a refusal stays said.
    if (!saving) setError(false);
    // Leaving a field to choose another item applies it: that choice stays.
    const chosen = (edited: Pick, other = (now: Pick) => now) =>
      setPick(now => now && (now.lane !== pick?.lane || now.index !== pick.index) ? other(now) : edited);
    const next = await change(action);
    if (!next) { setError(true); seek(pressed.current ?? at); return; }
    setJoin(undefined);
    setAiming(undefined);
    if (typeof action === "string") setPick(undefined);
    // Zooms are kept in order, the others where they were added.
    else if ("zoom" in action) {
      const { zooms } = next.edit;
      chosen({ lane: "zoom", index: action.zoom.index ?? nearest(zooms.map(([span]) => span), target) }, now => {
        const start = view.edit.zooms[now.index]?.[0]?.start;
        const index = now.lane === "zoom" ? zooms.findIndex(([span]) => span?.start === start) : -1;
        return index < 0 ? now : { lane: "zoom", index };
      });
    }
    else if ("mask" in action) chosen({ lane: "mask", index: action.mask.index ?? next.edit.masks.length - 1 });
    else if ("silence" in action) chosen({ lane: "silence", index: action.silence.index ?? next.edit.silence.length - 1 });
    else if ("drawing" in action) chosen({ lane: "drawing", index: action.drawing.index ?? next.edit.drawings.length - 1 });
    else if ("sound" in action) chosen({ lane: "sound", index: action.sound.index ?? next.edit.sounds.length - 1 });
    else if ("dip" in action) chosen({ lane: "dip", index: action.dip.index ?? next.edit.dips.length - 1 });
    else if ("speed" in action) chosen({ lane: "speed", index: action.speed.index ?? nearest(next.edit.speeds.map(([span]) => span), target) });
    // The others have another place now.
    else if ("removeDrawing" in action) setPick(undefined);
    const total = next.edit.duration;
    const time = Math.min(total, target);
    if (typeof action === "object" && "split" in action) {
      setRange({ start: time, end: points.find(n => n > time) ?? total });
    } else if (total !== duration) {
      // Another clock: the chosen passage is not the same any more.
      setRange({ start: 0, end: total });
      setLoop(false);
    }
    seek(Math.min(total, pressed.current ?? time));
    return next;
  };
  const keepFound = useEffectEvent(async (found: Found) => {
    const { of } = search!;
    setSearch(undefined);
    const chosen = pick;
    const next = await edit(found.edit);
    // What was chosen while a voice was listened to stays chosen.
    if (typeof found.edit === "object" && "sound" in found.edit) {
      const { index } = found.edit.sound;
      setPick(now => now?.lane === "sound" && now.index === index ? chosen : now);
    }
    if (next && found.change(next) === undefined) setSearch({ of, preview: next.preview, state: "none" });
  });
  // What is being drawn, placed or typed goes first.
  const ready = !busy && !saving && !hidden && !typing && searched?.found;
  useEffect(() => { if (ready) void keepFound(ready); }, [ready]);
  const reach = (which: keyof Span | "head", time: number) => {
    if (which === "head") return clamp(time, 0, duration);
    const value = which === "start" ? clamp(time, 0, range.end - 1) : clamp(time, range.start + 1, duration);
    // The other end may just have been typed.
    setRange(now => which === "start" ? { ...now, start: Math.min(value, now.end - 1) } : { ...now, end: Math.max(value, now.start + 1) });
    return value;
  };
  const move = (which: keyof Span | "head", time: number) => seek(reach(which, time));
  const snapped = (time: number, width: number, extra: number[]) => {
    if (!snap) return time;
    const near = [...points, ...extra, ...marks.map(({ time }) => time), Math.round(time / second) * second].reduce((a,b) => Math.abs(a-time) < Math.abs(b-time) ? a : b);
    return Math.abs(time - near) <= 6 * size / width ? near : time;
  };
  /** The film follows a moving target in stills. */
  const follow = (time: number, key?: string) => {
    dragged.current = { time, done: false, key };
    setAt(time);
    if (aiming || covered) return;
    setFailed(false);
    setScrub(now => ({ at: time, drawn: !!now?.drawn }));
  };
  /** The target stopped moving: the exact picture. */
  const settle = () => {
    const last = dragged.current;
    dragged.current = null;
    if (!last || last.done) return;
    seek(last.time);
    if (scrub?.drawn) setScrub({ drawn: true });
  };
  const slider = (which: keyof Span | "head", value: number, label: string) => {
    const drag = (e: PointerEvent, down = false) => {
      if (!e.currentTarget.hasPointerCapture(e.pointerId)) return;
      const box = ruler.current!.getBoundingClientRect();
      let time = Math.round(left + (e.clientX - box.left) * size / box.width);
      time = snapped(time, box.width, which === "head" ? [range.start, range.end] : []);
      time = reach(which, clamp(time, left, right));
      if (down) {
        // The release shows the picture. A running film stops at once.
        if (play?.running) seek(time); else setAt(time);
        dragged.current = { time, done: !!play?.running };
        pressed.current = time;
      } else if (time !== dragged.current?.time) follow(time);
    };
    return {
      role: "slider", tabIndex: 0, "aria-label": label, "aria-valuenow": value, "aria-valuetext": stamp(value),
      "aria-valuemin": which === "end" ? range.start + 1 : 0,
      "aria-valuemax": which === "start" ? range.end - 1 : duration,
      onPointerDown: (e: PointerEvent) => {
        if (busy) return;
        e.currentTarget.setPointerCapture(e.pointerId);
        applyTyped();
        setDragOrigin(left);
        drag(e, true);
      },
      onLostPointerCapture: () => {
        setDragOrigin(undefined);
        settle();
      },
      onPointerMove: (e: PointerEvent) => { if (dragOrigin !== undefined) drag(e); },
      onKeyDown: (e: KeyPress) => {
        const step = e.shiftKey ? second : second / 10;
        const to = { ArrowLeft: value-step, ArrowRight: value+step, ArrowUp: value+step, ArrowDown: value-step,
          Home: 0, End: duration, PageDown: value+size, PageUp: value-size }[e.key];
        if (to !== undefined) {
          e.preventDefault();
          if (!e.repeat) { held.current = e.key; move(which, to); }
          else if (held.current === e.key) follow(reach(which, to), e.key);
        }
        if (e.key === " " && !aiming && !covered) { e.preventDefault(); toggle(); }
      },
      onKeyUp: (e: KeyPress) => { if (dragged.current?.key === e.key) settle(); },
      onBlur: () => { if (dragged.current?.key) settle(); }
    };
  };
  const length = range.end-range.start;
  // Move the ruler inside the passage to check the target at another time.
  const aimedAt = aiming ? clamp(at, aiming.span.start, aiming.span.end - 1) : 0;
  const land = useMemo(() => lands(view.edit), [view.edit]);
  const place = () => {
    if (aiming?.lane === "note") {
      const area = cropOf(view.edit.film, aiming.rect);
      setNote({ ...note, pictures: note.pictures.map((one, i) => i === aiming.index ? { ...one, area } : one) });
      return setAiming(undefined);
    }
    if (aiming) void edit(aimed(view.edit, view.size, aiming), aiming.lane === "crop" ? at : aiming.span.start);
  };
  const cut = join === undefined ? undefined : cuts[join]?.[1];
  const source = sourceAt(view.edit.parts, at);
  const openJoin = (i: number) => {
    const [time,c] = cuts[i];
    seek(time);
    setJoin(i);
    setRestore(c.end-c.start);
  };

  // On the window: an edit disables the button that had the focus, and the page then has none.
  const onKey = useEffectEvent((e: KeyboardEvent) => {
    const from = e.target instanceof Element ? e.target : document.body;
    if (busy || saving || closing || from.matches("textarea, input:not([type=checkbox], [type=range])")) return;
    const key = e.key.toLowerCase();
    if (aiming) {
      if (key === "escape") setAiming(undefined);
      if (key === "enter" && !from.closest("button")) place();
      return;
    }
    // Drawing has its own, in the order of its gestures.
    if (drawing) return;
    if (e.ctrlKey && (key === "z" || key === "y")) {
      e.preventDefault();
      if (key === "z" && undo) void edit("undo");
      if (key === "y" && redo) void edit("redo");
    }
  });
  useEffect(() => {
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);
  /** The neighbouring part of the ruler, on the same place in it when there is one. */
  const turn = (way: 1 | -1) => seek(way > 0 ? Math.min(duration, at + size) : Math.max(0, Math.min(at - size, left - 1)));

  return <section className="flex min-h-0 flex-1 flex-col gap-2 p-3 text-xs"
    onFocus={e => setTyping(e.target.matches("input:not([type=checkbox])"))} onBlur={() => setTyping(false)}>
    <div className="flex min-h-42 flex-1 gap-3">
      <div className="relative flex min-w-0 flex-1 justify-center overflow-hidden rounded-xl bg-black">
        {!play && !busy && !failed && !aiming && !covered && !scrub?.drawn && poster}
        {scrub && !busy && !hidden && <Still key={url} address={still("frame")} at={scrub.at} label={t("project.frame")}
          className="absolute inset-0 size-full object-contain" onDrawn={() => {
            // The surface covers the page: it leaves once there is something to see instead.
            if (!dragged.current) return;
            stop.current();
            setScrub(now => now && { ...now, drawn: true });
          }} />}
        {dressing && !busy && !closing && <Still key={"dressed" + url} address={still("frame")} at={at} label={t("project.frame")} className="absolute inset-0 size-full object-contain" />}
        {guiding && !aiming && !closing && (stepped >= 0
          // Its words change nothing in it. No picture is given while an edit runs: the one asked then would stay refused.
          ? <Still key={url + JSON.stringify({ ...view.edit.guide!.steps[stepped], text: "" })} address={index => `${url}/step/${sequence()}/${index}/${index + 1}/mix`} at={busy ? undefined : stepped} label={t("project.guidePicture")} className="absolute inset-0 size-full object-contain" />
          : <Still key={"beside" + url} address={still("frame")} at={busy ? undefined : at} label={t("project.frame")} className="absolute inset-0 size-full object-contain" />)}
        <div ref={stage} className="absolute inset-0" />
        {checking && !closing && <NoteFiles key={packed.token} packed={packed} url={url} />}
        {aiming && !busy && !closing && <Aim key={url} address={still(aiming.lane === "note" ? "frame" : insideKept(aiming.lane) ? "part" : "still")} at={aimedAt} size={aimSize(view.edit, view.size, aiming.lane)} aiming={aiming} onChange={rect => setAiming({ ...aiming, rect })} />}
        {failed && !aiming && !covered && <p className="m-auto text-white" role="alert">{t("project.previewFailed")}</p>}
      </div>
      {voice !== undefined ? <Voice preview={view.preview!} start={voice} at={at} film={failed || play?.late ? "late" : play?.running ? "playing" : "still"} since={since}
        onFilm={running => seek(running ? voice : at, running)} onSaving={onSaving}
        onEnd={async (added, said) => {
          setSaid(said);
          if (added) await edit({ sound: { index: null, at: voice, clip: { at: voice, ...newClip(added, true) } } }, voice);
          setVoice(undefined);
        }} /> :
      drawing && (!closing || saving) ? <Drawings edit={view.edit} url={url} first={pick?.lane === "drawing" ? pick.index : undefined} film={view.size} at={Math.min(at, duration - 1)} range={range} busy={busy} still={still("bare")} stage={stage}
        onChange={change => edit(change)} onDone={() => setDrawing(false)} onRefused={onRefused}
        onSaving={on => { if (on) setError(false); onSaving(on); }} /> :
      dressing && (!closing || saving) ? <ProjectBackdrop edit={view.edit} size={view.size} busy={busy} onChange={change => edit(change)} onDone={() => setDressing(false)} onRefused={onRefused}
        onSaving={on => { if (on) setError(false); onSaving(on); }} /> :
      aiming ? <fieldset disabled={busy} className="flex w-[245px] flex-col gap-2 overflow-auto px-1">
        <strong>{t(AIMS[aiming.lane].title)}</strong>
        {aiming.lane !== "step" && aiming.lane !== "note" && <p>{t("project.aimHint")}</p>}
        <p>{t(AIMS[aiming.lane].hint)}</p>
        {aiming.lane === "crop" && <p className="tabular-nums">{keptSize(view.size, { crop: cropOf(view.size, aiming.rect) }).join(" × ")}</p>}
        {aiming.lane !== "note" && (aiming.lane === "mask" && view.edit.reframe.crop || view.edit.reframe.mirror || view.edit.reframe.turns > 0) && <p>{t("project.asRecorded")}</p>}
        <button className={button + " bg-gc-primary text-white hover:bg-(--gc-primary-h)"} onClick={place}>{t("editor.apply")}</button>
        <button className={button} onClick={() => setAiming(undefined)}>{t("project.cancel")}</button>
      </fieldset> :
      guiding && (!closing || saving) ? <ProjectGuide edit={view.edit} at={at} busy={busy} exporting={exporting} onSee={time => { pressed.current = time; seek(time); }}
        onFrame={index => aim(stepAt(view.edit, index))} onChange={change => edit(change)} onExport={onExportGuide} onDone={() => setGuiding(false)}
        onSaving={on => { if (on) setError(false); onSaving(on); }} /> :
      noting && !closing ? <ProjectNote preview={view.preview!} land={land} note={note} at={Math.min(at, duration - 1)} range={range} busy={busy} exporting={exporting} packed={checking ? packed : undefined}
        onNote={setNote} onPacked={setPacked} onSee={seek} onExport={onExportNote} onDone={() => setNoting(false)}
        onArea={index => { const { at, area } = note.pictures[index]; aim({ lane: "note", index, span: { start: at, end: at + 1 }, rect: area ?? [0, 0, ...view.edit.film] }); }} /> :
      <fieldset disabled={busy || saving} className="flex w-[245px] flex-col gap-2 overflow-auto px-1">
        <Time label={t("retouch.start")} value={range.start} max={duration} commit={n => move("start", n)} />
        <Time label={t("retouch.end")} value={range.end} max={duration} commit={n => move("end", n)} />
        <div className="flex justify-between tabular-nums text-gc-ink-2"><span>−{stamp(length)}</span><span>{t("retouch.kept")} {stamp(duration-length)}</span></div>
        <div className="flex gap-2">
          <button className={button + " flex-1"} disabled={points.includes(at)} onClick={() => edit({ split: at })}>{t("project.split")}</button>
          <button className={button + " flex-1"} disabled={length >= duration} onClick={() => edit({ remove: range },range.start)}>{t("project.cut")}</button>
        </div>
        <SoundsMoved edit={view.edit} range={range} />
        {cuts.length > 0 && <select className={field} aria-label={t("project.joins")} value={join ?? ""} onChange={e => openJoin(Number(e.target.value))}>
          <option value="" disabled>{t("project.joins")}</option>
          {cuts.map(([n,c],i) => <option key={i} value={i}>{stamp(n)} · {stamp(c.end-c.start)}</option>)}
        </select>}
        {cut && join !== undefined && <>
          <Time label={t("project.restore")} value={restore} max={cut.end-cut.start} commit={setRestore} />
          <div className="flex gap-1">{[true,false].map(side => <button key={String(side)} className={button + " flex-1"} disabled={!restore}
            onClick={() => edit({ restore: { index: join, left: side, ticks: restore } },cuts[join][0])}>{t(side ? "project.left" : "project.right")}</button>)}</div>
        </>}
        {marks.length > 0 && <div className="flex gap-2">
          <select className={field + " min-w-0 flex-1"} aria-label={t("project.marks")} value={marked?.index ?? ""} onChange={e => seek(marks.find(({ index }) => index === Number(e.target.value))!.time)}>
            <option value="" disabled>{t("project.marks")}</option>
            {marks.map(({ time, index }, n) => <option key={index} value={index}>{n + 1} · {stamp(time)}</option>)}
          </select>
          <button className={button} aria-label={t("project.markZoom")} title={t("project.markZoom")} disabled={!beside} onClick={() => beside && aim(aimAt(view.edit, view.size, "zoom", null, beside))}>{t("project.zoom")}</button>
          <button className={button} aria-label={t("project.markRemove")} title={t("project.markRemove")} disabled={!marked} onClick={() => marked && edit({ removeMark: marked.index })}>{t("project.cut")}</button>
        </div>}
        <Suggestions edit={view.edit} onSee={seeSuggested} onChange={(change, span) => void edit(change, span?.start)} />
        <Items edit={view.edit} range={range} pick={pick} onPick={setPick} onWatch={watch}
          onDraw={span => { stop.current(); setError(false); seek(at < span.start || at >= span.end ? span.start : at); setDrawing(true); }}
          onAim={(lane, index, span) => aim(aimAt(view.edit, view.size, lane, index, span))}
          onChange={(change, span) => void edit(change, span?.start)} />
        {spoken?.[0] && (spoken[1].under != null || spoken[1].clean) && <Cleaning key={"sound" + pick!.index} clean={spoken[1].clean} {...cleaning({ sound: pick!.index }, clean =>
          ({ sound: { index: pick!.index, at: spoken[0]!.start, clip: { ...spoken[1], clean: clean ?? undefined } } }))} />}
        <AddSounds edit={view.edit} at={at} range={range} said={said} onSaid={setSaid}
          onRecord={() => { seek(at); setError(false); since.current = undefined; setVoice(at); }} onSaving={onSaving} onChange={edit} />
        <Waits edit={view.edit} {...searching("waits", { findWaits: { preview: view.preview! } }, ({ found, edit }) => found ? { waits: found } : edit.waits.length ? null : undefined)}
          onSee={index => see(view.edit.waits[index][0])} onChange={(change, span) => void edit(change, span?.start)} />
        <Pauses edit={view.edit} {...searching("pauses", { findPauses: { preview: view.preview! } }, ({ found, edit }) => found ? { pauses: found } : edit.pauses.length ? null : undefined)}
          onSee={index => see(view.edit.pauses[index])} onChange={(change, span) => void edit(change, span?.start)} />
        <Reframing edit={view.edit} onCrop={() => aim(cropAt(view.edit, view.size))} onDress={() => { seek(at); setError(false); setDressing(true); }} onChange={change => void edit(change)} />
        <ProjectProfile view={view} onStart={() => { seek(at); setError(false); }} onSaving={onSaving} onRefused={onRefused} onChange={change => edit(change)} />
        <GuideEntry edit={view.edit} onOpen={() => {
          setError(false);
          seek(view.edit.guide?.steps.find(({ shown }) => shown !== null)?.shown ?? at);
          setGuiding(true);
        }} />
        {/* Its preparation would end the search that runs. */}
        <NoteEntry disabled={searched?.state === "running"} onOpen={() => { seek(at); setError(false); setNoting(true); }} />
        {view.edit.pointer && <PointerLook look={view.edit.pointer} onChange={pointer => void edit({ pointer })} />}
        {selected && <TrackControls key={selected.stream} selected={selected} name={trackName(selected,track)} solo={solo === selected.stream}
          listen={() => { setSolo(solo === selected.stream ? undefined : selected.stream); seek(at); }}
          edit={edit} protectedSound={view.edit.silence.length > 0 || cuts.length > 0 || view.edit.speeds.some(([, { muted }]) => muted)} mute={() => {
            if (selected.percent) levels.current.set(selected.stream, selected.percent);
            void edit({ level: { stream: selected.stream, percent: selected.percent ? 0 : levels.current.get(selected.stream) ?? 100 } });
          }} />}
        {selected && <Cleaning key={"track" + selected.stream} clean={selected.clean} {...cleaning({ track: selected.stream }, clean => ({ clean: { stream: selected.stream, clean } }))} />}
      </fieldset>}
    </div>
    {error && <p role="alert" className="text-gc-record">{t("project.editFailed")}</p>}
    <fieldset disabled={busy || saving || !!aiming} className="flex flex-wrap items-center gap-2">
      <button className={button} disabled={covered} onClick={toggle}>{t(play?.running ? "retouch.pause" : "retouch.play")}</button>
      <Time label={t("project.position")} value={at} max={duration} commit={n => seek(n)} />
      <span className="mr-auto text-gc-muted tabular-nums">/ {stamp(duration)} · {t("retouch.original")} <span className="inline-block min-w-[16ch]">{stamp(source)}</span></span>
      <span role={told === "failed" ? "alert" : "status"} className={told === "failed" ? "text-gc-record" : "text-gc-ink-2"}>{told === "done" ? t("prefs.copied") : told === "failed" ? t("project.copyFailed") : ""}</span>
      <button className={button} disabled={drawing || guiding || checking || copied?.state === "running"} aria-label={t("project.copyPicture")} title={t("project.copyPicture")} onClick={() => void copy()}>{icons.copy}</button>
      {cleaned && <button className={button} aria-pressed={raw} title={t("project.cleanRawHint")} onClick={() => { seek(at, play?.running); setOriginal(!raw); }}>{t("project.cleanRaw")}</button>}
      <button className={button} aria-pressed={loop} onClick={() => { seek(at); setLoop(!loop); }}>{t("project.loop")}</button>
      <button className={button} aria-pressed={snap} onClick={() => setSnap(!snap)}>{t("project.snap")}</button>
      <button className={button} disabled={!undo} onClick={() => edit("undo")}>{t("editor.undo")}</button>
      <button className={button} disabled={!redo} onClick={() => edit("redo")}>{t("editor.redo")}</button>
    </fieldset>
    <div className="flex items-center gap-3" inert={voice !== undefined}>
      <div className="grid w-28 grid-cols-[auto_1fr_auto] items-center gap-1 text-center">
        <button className={button} aria-label={t("project.out")} disabled={zoom === 1} onClick={() => setZoom(zoom/2)}>−</button>
        <span>×{zoom}</span>
        <button className={button} aria-label={t("project.in")} disabled={size <= second / 2} onClick={() => setZoom(zoom*2)}>+</button>
        {size < duration && <>
          <button className={button} aria-label={t("project.earlier")} disabled={busy || left <= 0} onClick={() => turn(-1)}>‹</button>
          <button className={button + " col-start-3"} aria-label={t("project.later")} disabled={busy || right >= duration} onClick={() => turn(1)}>›</button>
        </>}
      </div>
      <div ref={ruler} className="relative mr-2 flex-1">
        <div className="flex justify-between font-mono text-gc-muted">{[0,1,2,3,4].map(i => <span key={i}>{stamp(Math.round(left + i*size/4))}</span>)}</div>
        <div {...slider("head",at,t("project.ruler"))} className="relative h-8 cursor-crosshair touch-none overflow-hidden rounded-md bg-gc-fill-h">
          <div className="absolute inset-y-0 bg-gc-primary/30" style={{ left: position(range.start), width: 100*length/size + "%" }} />
          {splits.filter(visible).map(n => <div key={n} className="absolute inset-y-0 border-l border-dashed" style={{left:position(n)}} />)}
          <div className="absolute inset-y-0 w-0.5 bg-gc-record" style={{ left: position(at) }} />
        </div>
        {marks.map(({ time, index }, n) => visible(time) && <button key={index} data-mark className="absolute bottom-4 z-10 h-4 w-2.5 -translate-x-1/2 rounded-sm bg-gc-warn"
          aria-label={t("project.markAt").replace("{n}", String(n + 1)) + " " + stamp(time)} title={t("project.markAt").replace("{n}", String(n + 1)) + " " + stamp(time)}
          disabled={busy} style={{left:position(time)}} onClick={() => seek(time)} />)}
        {(["start","end"] as const).map(side => visible(range[side]) && <div key={side}
          {...slider(side,range[side],t(side==="start"?"retouch.start":"retouch.end"))}
          className="absolute bottom-0 h-8 w-3 -translate-x-1/2 cursor-ew-resize touch-none rounded bg-gc-primary text-center leading-8 text-white"
          style={{left:position(range[side])}}>‖</div>)}
        {cuts.map(([time,c],i) => visible(time) && <button key={c.start} className="absolute bottom-0 z-10 size-5 -translate-x-1/2 rounded bg-gc-ink text-gc-bg"
          aria-label={t("project.restore")+" "+stamp(time)} style={{left:position(time)}} onClick={() => openJoin(i)}>↔</button>)}
      </div>
    </div>
    <Lanes edit={view.edit} drawing={drawing} pick={pick} view={{ left, size }} busy={busy || hidden || saving || noting}
      snap={(time, width) => snapped(time, width, [at, range.start, range.end])} onPick={setPick} onSuggested={(lane, index) => lane === "zoom" ? seeSuggested(index) : see(lane === "speed" ? view.edit.waits[index][0] : view.edit.pauses[index])} onHide={hidden => void edit({ hideDrawings: hidden })} onChange={(change, span) => void edit(change, span.start)} />
    {audio.length>0 && <div className="max-h-[76px] min-h-8 space-y-1 overflow-y-auto">
      {audio.map((a,i) => {
        const heard = JSON.stringify([left, right, cuts, view.edit.silence, view.edit.speeds, a.percent, a.shiftMs, a.clean]);
        const waveUrl = busy || closing ? undefined : `${url}/wave/${wave}/${left}/${right}/${a.stream}`;
        return <button key={a.stream} aria-label={trackName(a,i)+" · "+a.percent+"%"} aria-pressed={track===i} className="flex w-full items-center gap-3 rounded-md py-0.5 pr-2 aria-pressed:bg-gc-fill-h" onClick={() => setTrack(i)}>
          <span className="w-28 truncate">{solo === a.stream ? t("project.solo") + " · " : ""}{trackName(a,i)} · {a.percent}%</span>
          <span className="relative min-w-0 flex-1 bg-gc-fill text-gc-primary"><Wave key={heard} url={waveUrl} />
          <span className="absolute inset-y-0 w-px bg-gc-record" style={{left:position(at)}} /></span>
        </button>;
      })}
    </div>}
  </section>;
}

function TrackControls({ selected, name, solo, listen, edit, protectedSound, mute }: {
  mute: () => void;
  selected: AudioTrack; name: string; solo: boolean; listen: () => void; edit: (c: ProjectChange) => void; protectedSound: boolean;
}) {
  const { stream, percent, shiftMs } = selected;
  const level = (value: number) => edit({ level: { stream, percent: value } });
  const shift = (ms: number) => edit({ shift: { stream, ms } });
  return <>
    <div className="flex items-center gap-1 border-t border-gc-line pt-2">
      <strong className="mr-auto">{name}</strong>
      <button className={button} aria-pressed={solo} onClick={listen}>{t("project.solo")}</button>
      <button className={button} aria-pressed={percent===0} onClick={mute}>{t("retouch.soundOff")}</button>
    </div>
    <Numeric label={t("project.level")} value={percent} min={0} max={200} commit={level} />
    <div className="flex flex-wrap items-center justify-between gap-1">
      <Numeric label={t("project.delay")} value={shiftMs} min={-2147483648} max={2147483647} disabled={protectedSound} commit={shift} />
      <button className={button} disabled={protectedSound || !shiftMs} onClick={() => shift(0)}>{t("project.reset")}</button>
    </div>
    {protectedSound && <p>{t("project.locked")}</p>}
  </>;
}
