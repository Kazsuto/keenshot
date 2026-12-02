import type { ReactNode } from "react";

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
};
