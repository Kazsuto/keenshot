import { getCurrentWindow } from "@tauri-apps/api/window";
import type { ReactNode } from "react";
import { t } from "../i18n";

/** The close button of a surface's header. It closes the window unless `onClick` does something else. */
export function CloseButton({ title, onClick = () => getCurrentWindow().close() }: { title?: string; onClick?: () => void }) {
  return (
    <button aria-label={t("window.close")} title={title} onClick={onClick} className="grid size-7 shrink-0 place-items-center rounded-full text-gc-ink-2 hover:bg-gc-fill-h hover:text-gc-ink">
      <svg width="10" height="10" viewBox="0 0 10 10" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round">
        <path d="M1 1l8 8M9 1l-8 8" />
      </svg>
    </button>
  );
}

/** Minimise, maximise and close, for a window that draws its own title bar. */
export function WindowButtons({ className, maximized }: { className: string; maximized?: boolean }) {
  const current = getCurrentWindow();
  return (
    <>
      <button aria-label={t("editor.minimize")} onClick={() => current.minimize()} className={className}>
        {icons.minimize}
      </button>
      <button aria-label={t("editor.maximize")} aria-pressed={maximized} onClick={() => current.toggleMaximize()} className={className}>
        {icons.maximize}
      </button>
      <button aria-label={t("window.close")} onClick={() => current.close()} className={className}>
        {icons.quit}
      </button>
    </>
  );
}

/** A maker of stroked square icons of `size` pixels, drawn with the text color. */
export const iconMaker = (size: number, strokeWidth: number) => (path: ReactNode) => (
  <svg
    width={size}
    height={size}
    viewBox={`0 0 ${size} ${size}`}
    fill="none"
    stroke="currentColor"
    strokeWidth={strokeWidth}
    strokeLinecap="round"
    strokeLinejoin="round"
  >
    {path}
  </svg>
);

/** The 16 px icons of the menus and the bar. */
const icon = iconMaker(16, 1.5);
export const icons = {
  area: icon(<path d="M2 5.5V3a1 1 0 0 1 1-1h2.5M10.5 2H13a1 1 0 0 1 1 1v2.5M14 10.5V13a1 1 0 0 1-1 1h-2.5M5.5 14H3a1 1 0 0 1-1-1v-2.5" />),
  preferences: icon(<path d="M2 4.5h4M10 4.5h4M2 11.5h6M12 11.5h2M8 3v3M10 10v3" />),
  quit: icon(<path d="M4 4l8 8M12 4l-8 8" />),
  rotate: icon(<path d="M3 3v3.5h3.5M3.4 6.5A5 5 0 1 1 3 9.5" />),
  flip: icon(<path d="M8 2v12M5.5 4.5L2 8l3.5 3.5zM10.5 4.5L14 8l-3.5 3.5z" />),
  swap: icon(<path d="M2.5 5.5h11M11 3l2.5 2.5L11 8M13.5 10.5h-11M5 8l-2.5 2.5L5 13" />),
  copy: icon(<path d="M5.5 5.5v-2a1 1 0 0 1 1-1h6a1 1 0 0 1 1 1v6a1 1 0 0 1-1 1h-2M3.5 5.5h6a1 1 0 0 1 1 1v6a1 1 0 0 1-1 1h-6a1 1 0 0 1-1-1v-6a1 1 0 0 1 1-1z" />),
  save: icon(<path d="M8 2.5v7.5M5 7l3 3 3-3M3 13.5h10" />),
  folder: icon(<path d="M2 4.5a1 1 0 0 1 1-1h3l1.5 1.5H13a1 1 0 0 1 1 1v6a1 1 0 0 1-1 1H3a1 1 0 0 1-1-1z" />),
  trash: icon(<path d="M2.5 4.5h11M6 4.5v-2h4v2M4 4.5l.7 9h6.6l.7-9" />),
  hide: icon(<path d="M2 8s2.2-4 6-4 6 4 6 4-2.200 4-6 4-6-4-6-4zM2.5 13.5l11-11" />),
  previous: icon(<path d="M3 8a5 5 0 1 0 1.6-3.7M3 2.5v3h3" />),
  fullscreen: icon(<path d="M3 2.5h10a1.5 1.5 0 0 1 1.5 1.5v6a1.5 1.5 0 0 1-1.5 1.5H3A1.5 1.5 0 0 1 1.5 10V4A1.5 1.5 0 0 1 3 2.5zM5.5 14h5" />),
  window: icon(<path d="M3.5 2.5h9a2 2 0 0 1 2 2v7a2 2 0 0 1-2 2h-9a2 2 0 0 1-2-2v-7a2 2 0 0 1 2-2zM1.5 6h13" />),
  bar: icon(<path d="M2.5 2.5h11v7h-11zM4.5 13h7" />),
  scroll: icon(<path d="M4.5 1.5h7a1 1 0 0 1 1 1v6.5M3.5 9V2.5a1 1 0 0 1 1-1M8 6v8.5M5.5 12l2.5 2.5 2.5-2.5" />),
  record: icon(<path d="M8 2a6 6 0 1 1 0 12A6 6 0 0 1 8 2zM8 5.5a2.5 2.5 0 1 1 0 5 2.5 2.5 0 0 1 0-5z" />),
  lock: icon(<path d="M4 7.5h8a1 1 0 0 1 1 1V13a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V8.5a1 1 0 0 1 1-1zM5.5 7.5V5a2.5 2.5 0 0 1 5 0v2.5" />),
  timer: icon(<path d="M8 4a5 5 0 1 1 0 10A5 5 0 0 1 8 4zM8 6.5V9l1.8 1.2M6.5 1.5h3" />),
  annotate: icon(<path d="M2.5 13.5l.8-3.2L10.6 3a1.4 1.4 0 0 1 2 0l.4.4a1.4 1.4 0 0 1 0 2l-7.3 7.3zM9.3 4.3l2.4 2.4" />),
  image: icon(<path d="M3 2.5h10a1 1 0 0 1 1 1v9a1 1 0 0 1-1 1H3a1 1 0 0 1-1-1v-9a1 1 0 0 1 1-1zM2.5 11l3.5-3.5 3 3 1.5-1.5 3 3M10.5 5.5h.01" />),
  paste: icon(<path d="M5.5 3H4a1 1 0 0 0-1 1v9.5a1 1 0 0 0 1 1h8a1 1 0 0 0 1-1V4a1 1 0 0 0-1-1h-1.5M6 1.8h4a.5.5 0 0 1 .5.5V4h-5V2.3a.5.5 0 0 1 .5-.5zM5.5 8h5M5.5 10.5h3.5" />),
  select: icon(<path d="M3.5 2.5l9 4.6-3.9 1.3-1.4 4.1z" />),
  rect: icon(<path d="M3.5 3.5h9a1 1 0 0 1 1 1v7a1 1 0 0 1-1 1h-9a1 1 0 0 1-1-1v-7a1 1 0 0 1 1-1z" />),
  arrow: icon(<path d="M3 13L13 3M6.5 3H13v6.5" />),
  text: icon(<path d="M3 3.5h10M8 3.5v10M6 13.5h4" />),
  /** The area's corners around a T: the text of an area. */
  ocr: icon(<path d="M2 5.5V3a1 1 0 0 1 1-1h2.5M10.5 2H13a1 1 0 0 1 1 1v2.5M14 10.5V13a1 1 0 0 1-1 1h-2.5M5.5 14H3a1 1 0 0 1-1-1v-2.5M5.5 5.5h5M8 5.5v5" />),
  undo: icon(<path d="M5 3L2.5 5.5 5 8M2.5 5.5h7a3.5 3.5 0 0 1 0 7H7" />),
  redo: icon(<path d="M11 3l2.5 2.5L11 8M13.5 5.5h-7a3.5 3.5 0 0 0 0 7H9" />),
  grip: icon(<path strokeWidth={2.2} d="M6 4h.01M10 4h.01M6 8h.01M10 8h.01M6 12h.01M10 12h.01" />),
  minimize: icon(<path d="M3.5 8h9" />),
  maximize: icon(<path d="M4 3.5h8a.5.5 0 0 1 .5.5v8a.5.5 0 0 1-.5.5H4a.5.5 0 0 1-.5-.5V4a.5.5 0 0 1 .5-.5z" />),
  rectf: icon(<path fill="currentColor" d="M3.5 3.5h9a1 1 0 0 1 1 1v7a1 1 0 0 1-1 1h-9a1 1 0 0 1-1-1v-7a1 1 0 0 1 1-1z" />),
  ell: icon(<ellipse cx="8" cy="8" rx="6" ry="4.5" />),
  ellf: icon(<ellipse cx="8" cy="8" rx="6" ry="4.5" fill="currentColor" />),
  line: icon(<path d="M3 13L13 3" />),
  measure: icon(<path d="M3 13L13 3M1.5 11.5l3 3M11.5 1.5l3 3" />),
  path: icon(<path d="M2.5 12.5l3-8 5 3 3-5M2.5 12.5h.01M5.5 4.5h.01M10.5 7.5h.01M13.5 2.5h.01" />),
  bubble: icon(<path d="M3 2.5h10a1 1 0 0 1 1 1v6a1 1 0 0 1-1 1H7.5L4.5 13.5v-3H3a1 1 0 0 1-1-1v-6a1 1 0 0 1 1-1z" />),
  count: icon(<path d="M8 2a6 6 0 1 1 0 12A6 6 0 0 1 8 2zM7 6.2L8.4 5v6" />),
  note: icon(<path d="M8 1.5A4.5 4.5 0 0 1 12.5 6c0 3.2-4.5 8.5-4.5 8.5S3.5 9.2 3.5 6A4.5 4.5 0 0 1 8 1.5zM7.1 4.6l1.2-.8v4.4" />),
  emoji: icon(<path d="M8 2a6 6 0 1 1 0 12A6 6 0 0 1 8 2zM5.5 9.5s.9 1.5 2.5 1.5 2.5-1.5 2.5-1.5M6 6.3h.01M10 6.3h.01" />),
  pencil: icon(<path d="M2.5 13.5l.8-3.2L10.6 3a1.4 1.4 0 0 1 2 0l.4.4a1.4 1.4 0 0 1 0 2l-7.3 7.3z" />),
  hl: icon(<path d="M9.5 2.5l4 4-5 5H6.5v-2zM6.5 11.5L4 14H2l2.5-4.5M2 14h12" />),
  eraser: icon(<path d="M6 13.5l-3.3-3.3a1 1 0 0 1 0-1.4l6.1-6.1a1 1 0 0 1 1.4 0l3.3 3.3a1 1 0 0 1 0 1.4L8 13.5zM5.2 6.2l4.6 4.6M6 13.5h8" />),
  mask: icon(<path d="M2.5 2.5h3v3h-3zM8.5 2.5h3v3h-3zM5.5 5.5h3v3h-3zM11.5 5.5h2v3h-2zM2.5 8.5h3v3h-3zM8.5 8.5h3v3h-3zM5.5 11.5h3v2h-3z" />),
  sensitive: icon(<path d="M8 1.5l5 2v4c0 3.2-2.2 5.6-5 7-2.8-1.4-5-3.8-5-7v-4zM5.5 8h5" />),
  spot: icon(<path d="M8 4.5a3.5 3.5 0 1 1 0 7 3.5 3.5 0 0 1 0-7zM8 1v1.5M8 13.5V15M1 8h1.5M13.5 8H15M3 3l1 1M12 12l1 1M3 13l1-1M12 4l1-1" />),
  loupe: icon(<path d="M7 2.5a4.5 4.5 0 1 1 0 9 4.5 4.5 0 0 1 0-9zM10.3 10.3L14 14M5 7h4M7 5v4" />),
  crop: icon(<path d="M4 1.5V12h10.5M1.5 4H12v10.5" />),
  cut: icon(<path d="M1.5 8h13M3 5.5V2.5h10v3M3 10.5v3h10v-3" />),
  background: icon(<path d="M2.5 2.5h11v11h-11zM5 5h6v6H5z" />),
  chevron: iconMaker(10, 1.5)(<path d="M3 4l2 2 2-2" />),
  pin: icon(<path d="M6 2.5h4l-.5 4 2 2v1h-7v-1l2-2zM8 9.5v4" />),
  duplicate: icon(<path d="M5.5 5.5h7a1 1 0 0 1 1 1v6a1 1 0 0 1-1 1h-7a1 1 0 0 1-1-1v-6a1 1 0 0 1 1-1zM2.5 10.5v-7a1 1 0 0 1 1-1h7M9 7.5v4M7 9.5h4" />),
  // Stacking order: an arrow for one step; two stacked squares, the filled one at the top or the bottom, for all the way.
  forward: icon(<path d="M8 13V3.5M4 7.5l4-4 4 4" />),
  front: icon(
    <>
      <path d="M10.5 5.5v-3h-8v8h3" />
      <path d="M5.5 5.5h8v8h-8z" fill="currentColor" />
    </>,
  ),
  backward: icon(<path d="M8 3v9.5M4 8.5l4 4 4-4" />),
  back: icon(
    <>
      <path d="M2.5 2.5h8v3h-5v5h-3z" fill="currentColor" />
      <path d="M5.5 5.5h8v8h-8z" />
    </>,
  ),
  keys: icon(<path d="M2.5 4h11a1 1 0 0 1 1 1v6a1 1 0 0 1-1 1h-11a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1zM4.5 6.5h1M7.5 6.5h1M10.5 6.5h1M5 9.5h6" />),
  check: icon(<path d="M3 8.5l3 3 7-7" />),
  agent: icon(<path d="M8 2l1.4 4.6L14 8l-4.6 1.4L8 14l-1.4-4.6L2 8l4.6-1.4z" />),
  info: icon(<path d="M8 2a6 6 0 1 1 0 12A6 6 0 0 1 8 2zM8 7.5V11M8 5h.01" />),
  gear: icon(<path d="M8 5.5a2.5 2.5 0 1 1 0 5 2.5 2.5 0 0 1 0-5zM8 1.5v2M8 12.5v2M1.5 8h2M12.5 8h2M3.4 3.4l1.4 1.4M11.2 11.2l1.4 1.4M3.4 12.6l1.4-1.4M11.2 4.8l1.4-1.4" />),
  clock: icon(<path d="M8 2a6 6 0 1 1 0 12A6 6 0 0 1 8 2zM8 4.8V8l2.2 1.4" />),
  grid: icon(<path d="M2.5 2.5h4.5v4.5H2.5zM9 2.5h4.5v4.5H9zM2.5 9h4.5v4.5H2.5zM9 9h4.5v4.5H9z" />),
  list: icon(<path d="M5.5 4h8M5.5 8h8M5.5 12h8M2.5 4h.01M2.5 8h.01M2.5 12h.01" />),
  gif: icon(<path d="M3 2.5h10a1 1 0 0 1 1 1v9a1 1 0 0 1-1 1H3a1 1 0 0 1-1-1v-9a1 1 0 0 1 1-1zM6.5 6.2v3.6L10 8z" />),
  picker: icon(<path d="M10 2.5l3.5 3.5-1.5 1.5-3.5-3.5zM9.5 5.5l-6 6V13h1.5l6-6M3.5 13l-1 1" />),
  mic: icon(<path d="M8 1.5a2 2 0 0 1 2 2v4a2 2 0 0 1-4 0v-4a2 2 0 0 1 2-2zM3.5 7.5a4.5 4.5 0 0 0 9 0M8 12v2.5" />),
  sound: icon(<path d="M2.5 6H5l3.5-3v10L5 10H2.5zM11 5.5a3.5 3.5 0 0 1 0 5" />),
  click: icon(<path d="M8 2.5a5.5 5.5 0 1 1 0 11 5.5 5.5 0 0 1 0-11zM8 6.5a1.5 1.5 0 1 1 0 3 1.5 1.5 0 0 1 0-3z" />),
  expand: icon(<path d="M9.5 2.5h4v4M6.5 13.5h-4v-4M13.5 2.5L9 7M2.5 13.5L7 9" />),
  pause: icon(<path d="M5.5 3.5v9M10.5 3.5v9" />),
  play: icon(<path d="M5 3l8 5-8 5z" fill="currentColor" stroke="none" />),
  restart: icon(<path d="M3 8a5 5 0 1 0 1.6-3.7M3 2.5v3h3" />),
  addCapture: icon(<path d="M2 5.5V3a1 1 0 0 1 1-1h2.5M10.5 2H13a1 1 0 0 1 1 1v2.5M14 10.5V13a1 1 0 0 1-1 1h-2.5M5.5 14H3a1 1 0 0 1-1-1v-2.5M8 5.5v5M5.5 8h5" />),
  project: icon(<path d="M8 2l6 3-6 3-6-3zM2 8l6 3 6-3M2 11l6 3 6-3" />),
  mark: icon(<path d="M4 14V2.500h8.500L10.500 5.500l2 3H4" />),
  video: icon(<path d="M2.5 4h8a1 1 0 0 1 1 1v6a1 1 0 0 1-1 1h-8a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1zM11.5 7l3-2v6l-3-2" />),
};
