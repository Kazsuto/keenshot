import { useEffect, useRef } from "react";
import { t } from "../i18n";

// Only the embedded trial UI uses the fixture protocol. No original media
// URL reaches the page. A seek owns a fresh player and all of its callbacks.
export function ProjectPreview() {
  const stage = useRef<HTMLElement>(null);

  useEffect(() => {
    // Keep one silent audio clock across seeks. A default output buffer
    // can advance the clock past the second picture of a 60 fps portion.
    const options = { sinkId: { type: "none" as const }, sampleRate: 48000, latencyHint: 128 / 48000 };
    const audio = new AudioContext(options);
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
      // Start the audio clock between refreshes. Starting on the first
      // presentation callback can make WebView2 skip early frames at 60 fps.
      await new Promise((resolve) => setTimeout(resolve, 4));
      if (!current()) return;
      try {
        await player.play();
        if (current()) return { hit, player };
      } catch (error) {
        if (current()) throw error;
      }
    }

    Object.assign(window, { previewSeek: seek, previewAudio: audio });
    return () => {
      sequence++;
      stop();
      void audio.close();
      Reflect.deleteProperty(window, "previewAudio");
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
