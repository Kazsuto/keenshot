import { locale } from "../i18n";

export const second = 10_000_000;

export function stamp(ticks: number) {
  const secs = Math.floor(ticks / second);
  const two = (n: number) => String(n).padStart(2, "0");
  const fraction = String(ticks % second).padStart(7, "0").replace(/0{1,4}$/, "");
  return `${two(Math.floor(secs / 3600))}:${two(Math.floor(secs / 60) % 60)}:${two(secs % 60)}.${fraction}`;
}

export function parseTime(draft: string | undefined, max: number) {
  const match = /^(?:(?:(\d+):)?([0-5]?\d):)?(\d+)(?:[.,](\d{1,7}))?$/.exec(draft?.trim() ?? "");
  const ticks = match ? (Number(match[1] ?? 0) * 3600 + Number(match[2] ?? 0) * 60 + Number(match[3])) * second
    + Number((match[4] ?? "").padEnd(7, "0")) : NaN;
  const valid = Number.isSafeInteger(ticks) && ticks <= max && (!match?.[2] || Number(match[3]) < 60);
  return valid ? ticks : undefined;
}

/** A length to compare with another one. */
export const lasts = (ticks: number) =>
  new Intl.NumberFormat(locale, { style: "unit", unit: "second", minimumFractionDigits: 1, maximumFractionDigits: 1 }).format(ticks / second);
