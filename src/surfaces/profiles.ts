// The video profiles: how a film looks, to give it to another one. A profile only holds settings, never a picture, a
// path or anything of the film it came from. They sit beside the presets of the image editor, under a key of their own.
import type { PointerLook } from "../commands";
import { DEFAULT_STYLE, type Style, sanitizeStyle, updateStored } from "../editor/style";

/** What surrounds a film: the look of the image editor, and what only a film has. */
export type Look = { style: Style; cover: boolean; blurred: boolean };
/** `pointer`: left out by a film that had none to draw. */
export type FilmLook = { look: Look | null; pointer?: PointerLook };
export type Profile = { id: string; name: string } & FilmLook;

export const PROFILES = "keenshot.videoProfiles";

function read(): Profile[] | null {
  let saved;
  try {
    saved = JSON.parse(localStorage.getItem(PROFILES) ?? "[]");
  } catch {
    return null;
  }
  if (!Array.isArray(saved) || !saved.every((p) => typeof p?.id === "string" && typeof p.name === "string")) return null;
  return saved.map(({ look, ...profile }) => ({ ...profile, look: look ? { style: sanitizeStyle(look.style), cover: !!look.cover, blurred: !!look.blurred } : null }));
}
export const loadProfiles = () => read() ?? [];
export const updateProfiles = (change: (profiles: Profile[]) => void) => updateStored(PROFILES, read, change);

/** Without what the film does not show: two looks that give the same film are the same. */
const shown = (look: Look | null): Look | null => look && {
  style: {
    ...look.style,
    ...(look.blurred ? { fill: DEFAULT_STYLE.fill, effect: DEFAULT_STYLE.effect } : look.style.effect === "none" && { strength: DEFAULT_STYLE.strength }),
    ...(look.style.shadow === "none" && { opacity: DEFAULT_STYLE.opacity }),
    ...(!look.style.inset && { insetColor: DEFAULT_STYLE.insetColor }),
  },
  cover: look.cover && look.style.format !== "auto",
  blurred: look.blurred,
};

/** Whether a film still looks as its profile says. What one of them has no pointer for is left aside. */
export function alike(profile: FilmLook, film: FilmLook) {
  const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);
  const { pointer } = film;
  return same(shown(profile.look), shown(film.look))
    && (!pointer || Object.entries(profile.pointer ?? {}).every(([key, value]) => same(value, pointer[key as keyof PointerLook])));
}
