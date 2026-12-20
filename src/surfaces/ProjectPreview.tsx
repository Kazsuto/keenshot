import { useEffect, useRef } from "react";
import { t } from "../i18n";

// Only the embedded trial UI uses the fixture protocol. No original media
// URL reaches the page. A seek owns a fresh player and all of its callbacks.
export function ProjectPreview() {
  const stage = useRef<HTMLElement>(null);

  useEffect(() => {
    let revision = 0;
    let sequence = 0;
    let stop = () => {};

    async function seek(version: number, index: number, prepare: (player: HTMLVideoElement) => () => void) {
      if (version < revision) return;
      revision = version;
      const id = ++sequence;
      stop();
      stop = () => {};
      const current = () => id === sequence && version === revision;
      const url = "http://asset.localhost";
      const result = await fetch(`${url}/render/${version}/${id}/${index}`);
      if (!current()) return;
      if (!result.ok) throw new Error("preview unavailable");
      const hit = await result.json();
      if (!current() || !stage.current) return;

      const player = document.createElement("video");
      player.className = "absolute inset-0 size-full object-contain p-4";
      player.crossOrigin = "anonymous";
      const disconnect = prepare(player);
      const ready = new Promise<boolean>((resolve, reject) => {
        stop = () => {
          player.muted = true;
          player.pause();
          disconnect();
          player.remove();
          player.removeAttribute("src");
          player.load();
          resolve(false);
        };
        player.onerror = () => current() && reject(new Error(player.error?.message));
        // Present the requested frame before letting the media clock run.
        // No previous portion can flash while the new decoder warms up.
        player.requestVideoFrameCallback(() => resolve(current()));
        stage.current?.replaceChildren(player);
        player.src = `${url}/read/${version}/${id}`;
      });
      if (!(await ready) || !current()) return;
      try {
        await player.play();
        if (current()) return { hit, player };
      } catch (error) {
        if (current()) throw error;
      }
    }

    Object.assign(window, { previewSeek: seek });
    return () => {
      sequence++;
      stop();
      Reflect.deleteProperty(window, "previewSeek");
    };
  }, []);

  return (
    <div className="flex h-full flex-col bg-black">
      <h1 className="p-3 text-[13px] font-semibold text-white">{t("retouch.title")}</h1>
      <main className="relative min-h-0 flex-1" ref={stage} />
    </div>
  );
}
