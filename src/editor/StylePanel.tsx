import { type CSSProperties, type ReactNode, useEffect, useRef, useState } from "react";
import { call } from "../commands";
import { GLASS, anchoredBelow } from "../components/Glass";
import { icons } from "../components/icon";
import { type Key, t } from "../i18n";
import { Seg } from "../surfaces/Preferences";
import { ColorPicker } from "./ColorPicker";
import type { Device } from "./devices";
import { GradientEditor } from "./GradientEditor";
import {
  COLORS,
  CORNERS,
  type CustomFill,
  DEFAULT_ID,
  DEFAULT_STYLE,
  type Fill,
  FORMATS,
  type Format,
  GRADIENTS,
  KEPT_GRADIENTS,
  NAME_LENGTH,
  SAVED,
  geometryOf,
  type Preset,
  type Style,
  TILTS,
  type Tilt,
  sanitizeStyle,
  gradientCss,
  loadSaved,
  pictures,
  presetStyle,
  updateSaved,
} from "./style";

const CHECKER = "repeating-conic-gradient(#c8c8cc 0 25%, #ffffff 0 50%) 0 0 / 10px 10px";
const FORMAT_LABELS: Partial<Record<Format, Key>> = { auto: "style.formatAuto", "4:5": "style.formatPortrait", "9:16": "style.formatStory", "1.91:1": "style.formatLink" };
/** The frames, in their groups of the list. */
const DEVICE_GROUPS: [Key, [Device, Key][]][] = [
  ["style.deviceGroupWindows", [["windows", "style.deviceWindow"], ["macos", "style.deviceDots"], ["browser", "style.deviceBrowser"]]],
  ["style.deviceGroupComputers", [["laptop", "style.deviceLaptop"], ["monitor", "style.deviceMonitor"]]],
  ["style.deviceGroupMobiles", [["phone", "style.devicePhone"], ["tablet", "style.deviceTablet"]]],
];
const TILT_LABELS: Record<Tilt, Key> = { none: "style.tiltNone", left: "style.tiltLeft", right: "style.tiltRight", back: "style.tiltBack", iso: "style.tiltIso" };
const TABS = ["gradients", "images", "colors"] as const;
type Tab = (typeof TABS)[number];
const tabOf = (fill: Fill): Tab => (fill.kind === "gradient" || fill.kind === "custom" ? "gradients" : fill.kind === "wallpaper" || fill.kind === "picture" ? "images" : "colors");
const same = (a: Fill, b: Fill) => JSON.stringify(a) === JSON.stringify(b);
/** Where a new gradient starts: drawn as the default background is. */
const FIRST_CUSTOM: CustomFill = { kind: "custom", shape: "diagonal", stops: [...GRADIENTS[0].stops] };
/** The cross that takes a kept tile away, shown while the tile is hovered. */
const removeCross = (label: string, onClick: () => void) => (
  <button
    aria-label={label}
    title={label}
    onClick={onClick}
    className="absolute -top-1.5 -right-1.5 hidden size-5 place-items-center rounded-full bg-gc-bg-2 text-gc-ink shadow-[0_0_0_1px_var(--gc-line)] group-hover:grid"
  >
    {icons.quit}
  </button>
);

type Props = {
  /** The look in force; `null`: no background, the capture leaves as it is. */
  look: Style | null;
  presetId: string;
  onLook: (look: Style | null, presetId?: string) => boolean;
  onSaveError: (error: unknown) => void;
  mine: string[];
  recent: string[];
  onAddMine: (color: string) => void;
  /** For a film, which has fewer settings: whether its background is the film itself, `blurred`, and whether it covers its room. */
  film?: { blurred: boolean; cover: boolean; onFilm: (change: { blurred?: boolean; cover?: boolean }) => void };
};

/** The formats of a film. */
const FILM_FORMATS: Format[] = ["auto", "16:9", "1:1", "9:16"];

/** The background panel: presets, the background, then margin, inset, corners, shadow, effect, position and format. */
export function StylePanel({ look, presetId, onLook, onSaveError, mine, recent, onAddMine, film }: Props) {
  const [saved, setSaved] = useState(loadSaved);
  const [tab, setTab] = useState<Tab>(() => film?.blurred ? "images" : tabOf((look ?? DEFAULT_STYLE).fill));
  const [name, setName] = useState("");
  const [renaming, setRenaming] = useState<{ id: string; name: string } | null>(null);
  const [own, setOwn] = useState<{ id: string; url: string }[]>([]);
  /** The original colours and shape identify the entry even when another editor removes a tile. */
  const [draft, setDraft] = useState<{ fill: CustomFill; original: CustomFill | null } | null>(null);
  const fileInput = useRef<HTMLInputElement>(null);
  const gradientEditor = useRef<HTMLDivElement>(null);

  const all: Preset[] = [{ id: DEFAULT_ID, name: "", style: DEFAULT_STYLE }, ...saved.presets];
  const active = all.find((preset) => preset.id === presetId) ?? all[0];
  const lastStyle = sanitizeStyle(active.style);
  const current = look ?? lastStyle;
  const changed = !!look && JSON.stringify(look) !== JSON.stringify(lastStyle);
  const set = (change: Partial<Style>) => {
    if (change.fill) film?.onFilm({ blurred: false });
    return onLook(sanitizeStyle({ ...current, ...change }));
  };
  /** The fill seen in the background. */
  const worn = film?.blurred ? null : look?.fill;
  const keep = async (change: (now: typeof saved) => void) => {
    try {
      setSaved(await updateSaved(change));
      return true;
    } catch (error) {
      onSaveError(error);
      return false;
    }
  };
  const presetName = (preset: Preset) => (preset.id === DEFAULT_ID ? t("style.default") : preset.name);

  useEffect(() => {
    const refresh = (event: StorageEvent) => {
      if (event.key === SAVED) setSaved(loadSaved());
    };
    window.addEventListener("storage", refresh);
    return () => window.removeEventListener("storage", refresh);
  }, []);

  useEffect(() => {
    let urls: string[] = [];
    pictures
      .list()
      .then((list) => {
        urls = list.map((entry) => URL.createObjectURL(entry.blob));
        setOwn(list.map((entry, i) => ({ id: entry.id, url: urls[i] })));
      })
      .catch(console.error);
    return () => urls.forEach((url) => URL.revokeObjectURL(url));
  }, []);

  const apply = (id: string) => {
    const style = presetStyle(id);
    if (style && onLook(style, id)) keep((now) => { now.last = id; });
  };
  const create = () => {
    const named = name.trim().slice(0, NAME_LENGTH);
    if (!named) return;
    const preset = { id: `s${Date.now()}`, name: named, style: sanitizeStyle(current) };
    const applied = onLook(current, preset.id);
    keep((now) => {
      now.presets.push(preset);
      if (applied) now.last = preset.id;
    });
    setName("");
  };
  const rename = () => {
    if (!renaming) return;
    const named = renaming.name.trim().slice(0, NAME_LENGTH);
    if (named) keep((now) => {
      const preset = now.presets.find((other) => other.id === renaming.id);
      if (preset) preset.name = named;
    });
    setRenaming(null);
  };
  const update = (preset: Preset) => {
    if (!confirm(t("style.updateConfirm").replace("{name}", preset.name))) return;
    const applied = onLook(look, preset.id);
    keep((now) => {
      const target = now.presets.find((other) => other.id === preset.id);
      if (!target) return;
      target.style = sanitizeStyle(current);
      if (applied) now.last = preset.id;
    });
  };
  /** Gone at once. The look it gave goes back to the built-in one; every capture stops wearing it. */
  const remove = async (preset: Preset) => {
    const removed = await keep((now) => {
      now.presets = now.presets.filter((other) => other.id !== preset.id);
      if (now.last === preset.id) now.last = DEFAULT_ID;
    });
    if (!removed) return;
    if (active.id === preset.id && look) onLook(DEFAULT_STYLE, DEFAULT_ID);
    const settings = await call("settings_get");
    if (settings.stylePreset === preset.id) await call("settings_set", { settings: { ...settings, stylePreset: null } });
  };
  const addPictures = async (files: File[]) => {
    let last: string | undefined;
    for (const file of files) {
      try {
        last = await pictures.add(file);
        setOwn((now) => [...now, { id: last!, url: URL.createObjectURL(file) }]);
      } catch (error) {
        console.error("background picture:", error);
      }
    }
    if (last) set({ fill: { kind: "picture", id: last } });
  };
  const removePicture = async (id: string) => {
    await pictures.remove(id).catch(console.error);
    setOwn((now) => now.filter((entry) => entry.id !== id));
    // A film has its own copy.
    if (!film && current.fill.kind === "picture" && current.fill.id === id) set({ fill: DEFAULT_STYLE.fill });
  };

  /** Opens the gradient editor on `fill`; every change shows at once on the capture. */
  const compose = (fill: CustomFill, original: CustomFill | null) => {
    setDraft({ fill, original });
    set({ fill });
    gradientEditor.current?.showPopover();
  };
  const edit = (fill: CustomFill) => {
    setDraft((now) => now && { ...now, fill });
    set({ fill });
  };
  const keepGradient = () => {
    if (!draft) return;
    const { original, fill } = draft;
    keep(({ gradients }) => {
      const index = original ? gradients.findIndex((other) => same(other, original)) : -1;
      // An edit elsewhere leaves this draft available as a new gradient.
      if (!gradients.some((other) => same(other, fill))) {
        if (index >= 0) gradients[index] = fill;
        else if (gradients.length < KEPT_GRADIENTS) gradients.push(fill);
        else return;
      }
      setDraft((now) => now === draft ? { fill, original: fill } : now);
    });
  };
  /** Only the list changes: a capture or preset wearing it keeps the whole gradient. */
  const removeGradient = (fill: CustomFill) => {
    keep(({ gradients }) => {
      const index = gradients.findIndex((other) => same(other, fill));
      if (index >= 0) gradients.splice(index, 1);
    });
    setDraft(null);
  };
  const keepState = draft && saved.gradients.some((other) => same(other, draft.fill)) ? "kept"
    : saved.gradients.length >= KEPT_GRADIENTS && !saved.gradients.some((other) => draft?.original && same(other, draft.original)) ? "full" : "ready";

  const tile = (fill: Fill, label: string, background: string, extra?: ReactNode, onOpen?: () => void) => (
    <span key={label + JSON.stringify(fill)} className="group relative">
      <button
        aria-label={label}
        title={label}
        aria-pressed={!!worn && same(worn, fill)}
        onClick={() => set({ fill })}
        onDoubleClick={onOpen}
        className={`block aspect-square w-full rounded-[7px] bg-cover bg-center shadow-[inset_0_0_0_1px_var(--gc-line)] ${worn && same(worn, fill) ? "outline-2 outline-offset-2 outline-(--gc-primary-h)" : "hover:brightness-110"}`}
        style={{ background }}
      />
      {extra}
    </span>
  );
  const seg = <V extends string | number>(label: Key, options: [V, string][], value: V | null, pick: (value: V) => void, disabled = false) => (
    <Seg small label={t(label)} options={options} value={value} onChange={pick} disabled={disabled} />
  );
  /** A setting with its value in a field, typed or slid. */
  const slider = (label: Key, field: "padding" | "inset" | "radius" | "opacity" | "strength", min: number, max: number, aside?: ReactNode, disabled = false) => (
    <div>
      <div className="flex h-7 items-center gap-2">
        <span className={`flex-1 ${disabled ? "opacity-40" : ""}`}>{t(label)}</span>
        {aside}
        <input
          type="number"
          min={min}
          max={max}
          aria-label={t(label)}
          disabled={disabled}
          value={current[field]}
          onChange={(event) => event.target.value !== "" && set({ [field]: Number(event.target.value) })}
          className="h-6 w-12 rounded-md bg-gc-fill px-1.5 text-right font-mono text-[12px] text-gc-primary-text tabular-nums shadow-[inset_0_0_0_1px_var(--gc-line)] disabled:opacity-40"
        />
      </div>
      <input
        type="range"
        min={min}
        max={max}
        aria-label={t(label)}
        disabled={disabled}
        value={current[field]}
        onChange={(event) => set({ [field]: Number(event.target.value) })}
        className="w-full accent-(--gc-primary-h) disabled:opacity-40"
      />
    </div>
  );
  /** A frame has its own edges and corners: the inset width, the corners and the balance wait. */
  const framed = current.device !== "none";
  const format = (
    <div className="flex items-center gap-2">
      <span className="flex-1">{t("style.format")}</span>
      <select
        aria-label={t("style.format")}
        value={current.format}
        onChange={(event) => set({ format: event.target.value as Format })}
        className="h-7 rounded-lg bg-gc-fill px-2 text-[12.5px] shadow-[inset_0_0_0_1px_var(--gc-line)]"
      >
        {(film ? FILM_FORMATS : FORMATS).map((format) => (
          <option key={format} value={format} className="bg-gc-bg-2 text-gc-ink">
            {FORMAT_LABELS[format] ? t(FORMAT_LABELS[format]) : format}
          </option>
        ))}
      </select>
    </div>
  );
  /** Beside a film, "Position" is a time. */
  const place = film ? "style.place" : "style.position";
  const nearest = CORNERS.reduce((best, radius) => (Math.abs(radius - current.radius) < Math.abs(best - current.radius) ? radius : best));

  return (
    <aside
      aria-label={t("editor.background")}
      onPointerDown={(event) => event.stopPropagation()}
      className={`flex shrink-0 flex-col gap-3 text-[13px] font-medium text-gc-ink ${film ? "" : "w-[276px] overflow-y-auto border-r border-gc-line p-3"}`}
    >
      {!film && <div className="flex items-center gap-1.5">
        <button
          popoverTarget="style-presets"
          title={t("style.presets")}
          style={{ anchorName: "--style-presets" } as CSSProperties}
          className="flex h-8 min-w-0 flex-1 items-center gap-2 rounded-lg bg-gc-fill px-2.5 text-left shadow-[inset_0_0_0_1px_var(--gc-line)] hover:bg-gc-fill-h"
        >
          <span className="truncate">{presetName(active)}</span>
          {changed && <span className="shrink-0 text-[11.5px] text-gc-muted">· {t("style.modified")}</span>}
          <span className="ml-auto shrink-0 text-gc-muted">{icons.chevron}</span>
        </button>
        <div id="style-presets" popover="auto" role="menu" style={anchoredBelow("--style-presets")} className={`w-[252px] p-[5px] ${GLASS}`}>
          {all.map((preset) => (
            <div key={preset.id} className="flex items-center gap-0.5">
              {renaming?.id === preset.id ? (
                <input
                  autoFocus
                  aria-label={t("style.rename")}
                  maxLength={NAME_LENGTH}
                  value={renaming.name}
                  onChange={(event) => setRenaming({ ...renaming, name: event.target.value })}
                  onKeyDown={(event) => {
                    event.stopPropagation();
                    if (event.key === "Enter") rename();
                    if (event.key === "Escape") {
                      event.preventDefault();
                      setRenaming(null);
                    }
                  }}
                  onBlur={rename}
                  className="h-7 min-w-0 flex-1 rounded-[7px] bg-gc-fill px-2 text-[13px]"
                />
              ) : (
                <button
                  role="menuitemradio"
                  aria-checked={preset.id === active.id}
                  popoverTarget="style-presets"
                  popoverTargetAction="hide"
                  onClick={() => apply(preset.id)}
                  className="flex h-7 min-w-0 flex-1 items-center gap-2 rounded-[7px] px-[9px] text-left hover:bg-gc-primary hover:text-white"
                >
                  <span className="truncate">{presetName(preset)}</span>
                  {preset.id === active.id && <span className="ml-auto">✓</span>}
                </button>
              )}
              {preset.id !== DEFAULT_ID && (
                <>
                  <button aria-label={`${t("style.rename")} · ${preset.name}`} title={t("style.rename")} onClick={() => setRenaming({ id: preset.id, name: preset.name })} className="grid size-7 shrink-0 place-items-center rounded-full text-gc-ink-2 hover:bg-gc-fill-h hover:text-gc-ink">
                    {icons.pencil}
                  </button>
                  <button aria-label={`${t("style.update")} · ${preset.name}`} title={t("style.update")} onClick={() => update(preset)} className="grid size-7 shrink-0 place-items-center rounded-full text-gc-ink-2 hover:bg-gc-fill-h hover:text-gc-ink">
                    {icons.save}
                  </button>
                  <button aria-label={`${t("style.delete")} · ${preset.name}`} title={t("style.delete")} onClick={() => remove(preset)} className="grid size-7 shrink-0 place-items-center rounded-full text-gc-ink-2 hover:bg-gc-fill-h hover:text-gc-record">
                    {icons.trash}
                  </button>
                </>
              )}
            </div>
          ))}
          <hr className="mx-[9px] my-[5px] h-px border-0 bg-gc-line" />
          <form
            className="flex items-center gap-1.5 p-1"
            onSubmit={(event) => {
              event.preventDefault();
              create();
            }}
          >
            <input
              aria-label={t("style.name")}
              placeholder={t("style.name")}
              maxLength={NAME_LENGTH}
              value={name}
              onChange={(event) => setName(event.target.value.slice(0, NAME_LENGTH))}
              onKeyDown={(event) => event.stopPropagation()}
              className="h-7 min-w-0 flex-1 rounded-lg bg-gc-fill px-2 text-[13px] shadow-[inset_0_0_0_1px_var(--gc-line)]"
            />
            <button type="submit" disabled={!name.trim()} className="h-7 rounded-lg bg-gc-primary px-2.5 text-[12.5px] font-[550] text-white disabled:opacity-40">
              {t("style.save")}
            </button>
          </form>
        </div>
      </div>}

      <button
        aria-pressed={!look}
        onClick={() => onLook(null)}
        className={`h-8 rounded-[9px] text-[13px] font-[550] shadow-[inset_0_0_0_1px_var(--gc-line)] ${!look ? "bg-gc-seg text-gc-seg-ink shadow-gc-seg" : "bg-gc-fill hover:bg-gc-fill-h"}`}
      >
        {t("style.none")}
      </button>
      {film && format}
      {film && current.format !== "auto" && (
        <div className="grid gap-1.5">
          <div className="flex items-center gap-2">
            <span className="flex-1">{t("style.room")}</span>
            {seg("style.room", [["fit", t("style.fit")], ["cover", t("style.cover")]], film.cover ? "cover" : "fit", (room) => film.onFilm({ cover: room === "cover" }))}
          </div>
          <p className="text-[12px] font-normal text-gc-muted">{t(film.cover ? "style.coverHint" : "style.fitHint")}</p>
        </div>
      )}

      {seg("style.background", TABS.map((name) => [name, t(`style.${name}`)]), tab, setTab)}
      <div className="grid grid-cols-5 gap-1.5">
        {tab === "gradients" && (
          <>
            {GRADIENTS.map((gradient, index) => tile({ kind: "gradient", index }, `${t("style.gradients")} ${index + 1}`, gradientCss(gradient)))}
            {saved.gradients.length > 0 && <span className="col-span-5 mt-1 text-[12px] text-gc-muted">{t("style.myGradients")}</span>}
            {saved.gradients.map((fill, index) =>
              tile(
                fill,
                `${t("style.myGradient")} ${index + 1} · ${t("style.gradientEditHint")}`,
                gradientCss(geometryOf(fill)),
                removeCross(t("style.gradientRemove"), () => removeGradient(fill)),
                () => compose(fill, fill),
              ),
            )}
            <button
              aria-label={t("style.gradientNew")}
              title={t("style.gradientNew")}
              onClick={() => compose(current.fill.kind === "custom" ? current.fill : FIRST_CUSTOM, null)}
              style={{ anchorName: "--style-gradient" } as CSSProperties}
              className="grid aspect-square place-items-center rounded-[7px] text-[18px] text-gc-muted shadow-[inset_0_0_0_1px_var(--gc-line-2)] hover:bg-gc-fill-h"
            >
              +
            </button>
          </>
        )}
        <div ref={gradientEditor} id="style-gradient" popover="auto" style={anchoredBelow("--style-gradient")} className={GLASS}>
          {draft && <GradientEditor value={draft.fill} onChange={edit} keep={keepState} onKeep={keepGradient} mine={mine} recent={recent} onAddMine={onAddMine} />}
        </div>
        {tab === "images" && (
          <>
            {film && (
              <button
                aria-label={t("style.film")}
                title={t("style.film")}
                aria-pressed={film.blurred}
                onClick={() => film.onFilm({ blurred: true })}
                className={`grid aspect-square place-items-center rounded-[7px] bg-gc-fill text-gc-ink-2 shadow-[inset_0_0_0_1px_var(--gc-line)] ${film.blurred ? "outline-2 outline-offset-2 outline-(--gc-primary-h)" : "hover:bg-gc-fill-h"}`}
              >
                {icons.video}
              </button>
            )}
            {tile({ kind: "wallpaper" }, t("style.wallpaper"), "linear-gradient(160deg, #1d2434, #46618a)", (
              <span className="pointer-events-none absolute inset-0 grid place-items-center text-white">{icons.fullscreen}</span>
            ))}
            {own.map((entry) =>
              tile({ kind: "picture", id: entry.id }, t("style.picture"), `center / cover url(${entry.url})`, removeCross(t("style.removePicture"), () => removePicture(entry.id))),
            )}
            <button
              aria-label={t("style.addPictures")}
              title={t("style.addPictures")}
              onClick={() => fileInput.current?.click()}
              className="grid aspect-square place-items-center rounded-[7px] text-[18px] text-gc-muted shadow-[inset_0_0_0_1px_var(--gc-line-2)] hover:bg-gc-fill-h"
            >
              +
            </button>
            <input
              ref={fileInput}
              type="file"
              multiple
              accept="image/png,image/jpeg,image/webp,image/avif"
              hidden
              onChange={(event) => {
                const files = [...(event.target.files ?? [])];
                event.target.value = "";
                addPictures(files);
              }}
            />
          </>
        )}
        {tab === "colors" && (
          <>
            {!film && tile({ kind: "transparent" }, t("style.transparent"), CHECKER)}
            {COLORS.map((color) => tile({ kind: "color", color }, color.toUpperCase(), color))}
            <button
              popoverTarget="style-color"
              aria-label={t("style.customColor")}
              title={t("style.customColor")}
              style={{ anchorName: "--style-color", background: "conic-gradient(#ff3b30, #ffe14d, #30d158, #42aef7, #8b5cf6, #ff3b30)" } as CSSProperties}
              className="aspect-square rounded-[7px] shadow-[inset_0_0_0_1px_var(--gc-line)]"
            />
            <div id="style-color" popover="auto" style={anchoredBelow("--style-color")} className={GLASS}>
              <ColorPicker
                value={current.fill.kind === "color" ? current.fill.color : "#ffffff"}
                mine={mine}
                recent={recent}
                onPick={(color) => set({ fill: { kind: "color", color } })}
                onAddMine={onAddMine}
              />
            </div>
          </>
        )}
      </div>

      {!film && <div className="grid gap-1.5">
        <div className="flex items-center gap-2">
          <span className="flex-1">{t("style.device")}</span>
          <select
            aria-label={t("style.device")}
            value={current.device}
            onChange={(event) => set({ device: event.target.value as Device })}
            className="h-7 rounded-lg bg-gc-fill px-2 text-[12.5px] shadow-[inset_0_0_0_1px_var(--gc-line)]"
          >
            <option value="none" className="bg-gc-bg-2 text-gc-ink">
              {t("style.deviceNone")}
            </option>
            {DEVICE_GROUPS.map(([group, devices]) => (
              <optgroup key={group} label={t(group)} className="bg-gc-bg-2 text-gc-muted">
                {devices.map(([device, label]) => (
                  <option key={device} value={device} className="bg-gc-bg-2 text-gc-ink">
                    {t(label)}
                  </option>
                ))}
              </optgroup>
            ))}
          </select>
        </div>
        {framed && (
          <>
            <div className="flex justify-end">
              {seg("style.deviceTheme", [["light", t("style.deviceLight")], ["dark", t("style.deviceDark")]], current.deviceTheme, (deviceTheme) => set({ deviceTheme }))}
            </div>
            <p className="text-[12px] font-normal text-gc-muted">{t("style.deviceHint")}</p>
          </>
        )}
      </div>}

      {!film && <div className="flex items-center gap-2">
        <span className="flex-1">{t("style.tilt")}</span>
        <select
          aria-label={t("style.tilt")}
          title={t("style.tiltHint")}
          value={current.tilt}
          onChange={(event) => set({ tilt: event.target.value as Tilt })}
          className="h-7 rounded-lg bg-gc-fill px-2 text-[12.5px] shadow-[inset_0_0_0_1px_var(--gc-line)]"
        >
          {TILTS.map((tilt) => (
            <option key={tilt} value={tilt} className="bg-gc-bg-2 text-gc-ink">
              {t(TILT_LABELS[tilt])}
            </option>
          ))}
        </select>
      </div>}

      {slider("style.padding", "padding", 0, 200)}
      {slider(
        "style.inset",
        "inset",
        0,
        200,
        <>
          {!film && <button
            aria-pressed={current.insetColor === null}
            title={t("style.insetAuto")}
            onClick={() => set({ insetColor: null })}
            className={`h-[22px] rounded-md px-2 text-[11.5px] font-semibold ${current.insetColor === null ? "bg-gc-seg text-gc-seg-ink shadow-gc-seg" : "bg-gc-fill text-gc-ink-2 hover:bg-gc-fill-h"}`}
          >
            {t("style.auto")}
          </button>}
          <button
            popoverTarget="style-inset"
            aria-label={t("style.insetColor")}
            title={t("style.insetColor")}
            style={{ anchorName: "--style-inset", background: current.insetColor ?? CHECKER } as CSSProperties}
            className="size-[18px] rounded-full shadow-[inset_0_0_0_1px_var(--gc-line-2)]"
          />
          <div id="style-inset" popover="auto" style={anchoredBelow("--style-inset")} className={GLASS}>
            <ColorPicker value={current.insetColor ?? "#ffffff"} mine={mine} recent={recent} onPick={(insetColor) => set({ insetColor })} onAddMine={onAddMine} />
          </div>
        </>,
        framed,
      )}
      <div className="grid gap-1.5">
        <div className="flex items-center gap-2">
          <span className={`flex-1 ${framed ? "opacity-40" : ""}`}>{t("style.corners")}</span>
          {seg("style.corners", CORNERS.map((radius, index) => [radius, t(`corner.${index}` as Key)]), nearest, (radius) => set({ radius }), framed)}
        </div>
        {slider("style.radius", "radius", 0, 50, undefined, framed)}
      </div>
      <div className="grid gap-1.5">
        <div className="flex items-center gap-2">
          <span className="flex-1">{t("style.shadow")}</span>
          {seg("style.shadow", [["none", t("style.shadowNone")], ["spread", t("style.shadowSpread")], ["hug", t("style.shadowHug")]], current.shadow, (shadow) => set({ shadow }))}
        </div>
        {slider("style.opacity", "opacity", 20, 100, undefined, current.shadow === "none")}
      </div>
      <div className="grid gap-1.5">
        {!film?.blurred && <div className="flex items-center gap-2">
          <span className="flex-1">{t("style.effect")}</span>
          {seg("style.effect", [["none", t("style.effectNone")], ["blur", t("style.effectBlur")], ["grain", t("style.effectGrain")]], current.effect, (effect) => set({ effect }))}
        </div>}
        {(film?.blurred || current.effect !== "none") && slider(film?.blurred ? "style.effectBlur" : "style.strength", "strength", 1, 10)}
      </div>
      <div className="flex items-center gap-3">
        <span className="flex-1">{t(place)}</span>
        <div role="radiogroup" aria-label={t(place)} className="grid grid-cols-3 gap-[3px]">
          {Array.from({ length: 9 }, (_, align) => (
            <button
              key={align}
              role="radio"
              aria-checked={current.align === align}
              aria-label={t(`style.align${align}` as Key)}
              title={t(`style.align${align}` as Key)}
              onClick={() => set({ align })}
              className={`h-[13px] w-[18px] rounded-[3px] ${current.align === align ? "bg-(--gc-primary-h)" : "bg-gc-fill-h hover:bg-gc-line-2"}`}
            />
          ))}
        </div>
        {!film && <label className={`flex items-center gap-1.5 ${framed ? "opacity-40" : ""}`} title={t(framed ? "style.deviceHint" : "style.balanceHint")}>
          <input type="checkbox" checked={current.balance} disabled={framed} onChange={(event) => set({ balance: event.target.checked })} className="accent-(--gc-primary-h)" />
          {t("style.balance")}
        </label>}
      </div>
      {!film && format}
    </aside>
  );
}
