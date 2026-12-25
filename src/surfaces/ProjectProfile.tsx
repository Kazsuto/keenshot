import { useEffect, useEffectEvent, useState } from "react";
import { DRAW_FULL, type ProjectChange, type ProjectView } from "../commands";
import { PresetMenu } from "../editor/PresetMenu";
import { NAME_LENGTH, pictureOf } from "../editor/style";
import { t, type Key } from "../i18n";
import { backdropOf, LOST, lookOf } from "./ProjectBackdrop";
import { button } from "./ProjectFields";
import { alike, loadProfiles, type Profile, PROFILES, updateProfiles } from "./profiles";

const MENU = "video-profiles";
const menu = () => document.getElementById(MENU)!;

/** The profile of the film: its background, its format, its pointer and how it is exported, to give them to another one. */
export function ProjectProfile({ view: { edit, size, mp4, gif }, onStart, onSaving, onRefused, onChange }: {
  view: ProjectView; onStart: () => void; onSaving: (on: boolean) => void; onRefused: () => void; onChange: (change: ProjectChange) => Promise<unknown>;
}) {
  const [profiles, setProfiles] = useState(loadProfiles);
  /** The profile whose update waits for its confirmation. */
  const [asked, setAsked] = useState<string>();
  const [failed, setFailed] = useState<Key>();
  useEffect(() => {
    const refresh = (event: StorageEvent) => { if (event.key === PROFILES) setProfiles(loadProfiles()); };
    window.addEventListener("storage", refresh);
    return () => window.removeEventListener("storage", refresh);
  }, []);
  const film = { look: edit.backdrop && lookOf(edit.backdrop), pointer: edit.pointer ?? undefined, movie: mp4.set, gif: gif.set };
  const worn = profiles.find(({ id }) => id === edit.profile);
  const changed = !!worn && !alike(worn, film);
  // The question goes with the difference it is about.
  if (asked && !changed) setAsked(undefined);
  const said = (key: Key, { name }: Profile) => t(key).replace("{name}", () => name);

  const fail = (error: unknown, otherwise: Key) => {
    console.error(error);
    setFailed(error === LOST ? "project.profileLost" : error === DRAW_FULL ? "project.backdropFull" : otherwise);
  };
  const keep = async (change: (all: Profile[]) => void) => {
    setFailed(undefined);
    try {
      setProfiles(await updateProfiles(change));
      return true;
    } catch (error) {
      fail(error, "project.profileFailed");
      return false;
    }
  };
  /** The film is where it is now, not where it was when the profile was chosen. */
  const send = useEffectEvent(onChange);
  /** Nothing else changes the project meanwhile, and its window waits. */
  const work = async (act: () => Promise<unknown>) => {
    setFailed(undefined);
    onStart();
    onSaving(true);
    try {
      await act();
    } catch (error) {
      onRefused();
      fail(error, "project.editFailed");
    } finally {
      onSaving(false);
    }
  };
  const apply = (profile: Profile) => {
    const again = profile.id === edit.profile && !changed;
    // The wallpaper of this PC may be another one since.
    if (again && profile.look?.style.fill.kind !== "wallpaper") return;
    void work(async () => {
      const backdrop = profile.look && (await backdropOf(profile.look, edit, size, true));
      if (again && backdrop?.picture === edit.backdrop?.picture) return;
      await send({ profile: { id: profile.id, backdrop, pointer: edit.pointer && { ...edit.pointer, ...profile.pointer }, movie: profile.movie, gif: profile.gif } });
    });
  };
  /** The look of the film, unless another one could not have its background. */
  const taken = async () => {
    const { look } = film;
    if (look?.style.fill.kind === "picture" && !(await pictureOf(look.style.fill))) throw LOST;
    return film;
  };
  const create = (name: string) => {
    menu().hidePopover();
    void work(async () => {
      const profile = { id: crypto.randomUUID(), name, ...(await taken()) };
      if (await keep((all) => all.push(profile))) await send({ profile: { id: profile.id, backdrop: edit.backdrop, pointer: edit.pointer, movie: profile.movie, gif: profile.gif } });
    });
  };
  const update = async ({ id }: Profile) => {
    setAsked(undefined);
    try {
      const { pointer, ...rest } = await taken();
      await keep((all) => {
        const profile = all.find((other) => other.id === id);
        // One without a pointer to draw says nothing about it.
        if (profile) Object.assign(profile, { ...rest, pointer: pointer ?? profile.pointer });
      });
    } catch (error) {
      fail(error, "project.profileFailed");
    }
  };
  const duplicate = async (from: Profile) => {
    const room = NAME_LENGTH - t("project.profileCopy").replace("{name}", "").length;
    const copy = { ...from, id: crypto.randomUUID(), name: said("project.profileCopy", { ...from, name: from.name.slice(0, room).trim() }) };
    return await keep((all) => all.splice(all.findIndex(({ id }) => id === from.id) + 1, 0, copy)) ? copy : undefined;
  };

  return (
    <div className="flex flex-col gap-1.5 border-t border-gc-line pt-2">
      <strong>{t("project.profile")}</strong>
      <PresetMenu id={MENU} className="w-[anchor-size(width)] text-[12.5px]" label={t("project.profiles")} field={t("project.profileName")} all={profiles}
        active={worn?.id} name={worn?.name ?? t("project.profileNone")} changed={changed} onApply={apply}
        onRename={({ id }, name) => void keep((all) => { const profile = all.find((other) => other.id === id); if (profile) profile.name = name; })}
        onDuplicate={duplicate} askRemove={(profile) => said("project.profileRemoveConfirm", profile)}
        onRemove={({ id }) => void keep((all) => { const at = all.findIndex((other) => other.id === id); if (at >= 0) all.splice(at, 1); })} onCreate={create} />
      {failed && <p role="alert" className="text-gc-record">{t(failed)}</p>}
      {worn && changed && (asked === worn.id ? (
        <div role="group" aria-label={t("project.profileUpdate")} className="flex flex-col gap-1.5" onKeyDown={(event) => { if (event.key === "Escape") setAsked(undefined); }}>
          <p>{said("project.profileUpdateConfirm", worn)}</p>
          <div className="flex gap-1">
            <button autoFocus className={button} onClick={() => setAsked(undefined)}>{t("project.cancel")}</button>
            <button className={button} onClick={() => void update(worn)}>{t("project.profileUpdate")}</button>
          </div>
        </div>
      ) : <>
        <p role="status">{said("project.profileChanged", worn)}</p>
        <div className="flex flex-wrap gap-1">
          <button className={button} onClick={() => setAsked(worn.id)}>{t("project.profileUpdate")}</button>
          <button className={button} onClick={() => { menu().showPopover(); menu().querySelector<HTMLInputElement>("form input")!.focus(); }}>{t("project.profileNew")}</button>
        </div>
      </>)}
      <p className="text-gc-ink-2">{t("project.profileHint")}</p>
    </div>
  );
}
