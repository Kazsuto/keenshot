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
