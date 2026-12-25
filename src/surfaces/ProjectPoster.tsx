import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { t } from "../i18n";

async function fetched(url: string, signal: AbortSignal, canvas: HTMLCanvasElement) {
  const response = await fetch(url, { signal, cache: "no-store" });
  if (!response.ok) throw Error();
  const bitmap = await createImageBitmap(await response.blob());
  if (!signal.aborted) {
    canvas.width = bitmap.width;
    canvas.height = bitmap.height;
    canvas.getContext("2d")?.drawImage(bitmap, 0, 0);
  }
  bitmap.close();
}

/**
 * A protected picture of the film. An <img> can reuse a decoded resource even after its grant was revoked:
 * never put the address in the image cache, and drop the canvas on revocation.
 */
export function Poster({ url, label, className }: { url: string; label: string; className: string }) {
  const ref = useRef<HTMLCanvasElement>(null);
  const [failed, setFailed] = useState(false);
  useLayoutEffect(() => {
    const request = new AbortController();
    const canvas = ref.current!;
    fetched(url, request.signal, canvas).catch(() => !request.signal.aborted && setFailed(true));
    return () => {
      request.abort();
      canvas.width = 0;
    };
  }, [url]);
  return failed ? <p role="alert" className="text-gc-muted">{t("project.openFailed")}</p> :
    <canvas ref={ref} width={0} role="img" aria-label={label} className={className} />;
}

/**
 * The film at `at`, for a target that moves: each picture stays until the next one is there. One request at a time,
 * and always the last target in the end. `at` undefined keeps what is drawn, and asks again only for what was refused.
 * Key it by grant: only unmounting clears it.
 */
export function Still({ address, at, label, className, onDrawn }: {
  address: (at: number) => string; at?: number; label: string; className: string; onDrawn?: () => void;
}) {
  const ref = useRef<HTMLCanvasElement>(null);
  const target = useRef<number>(undefined);
  const drawn = useRef<number>(undefined);
  const busy = useRef(false);
  const request = useRef<AbortController>(null);
  const [failed, setFailed] = useState(false);
  useLayoutEffect(() => {
    const canvas = ref.current!;
    const now = request.current = new AbortController();
    return () => {
      now.abort();
      canvas.width = 0;
    };
  }, []);
  useEffect(() => {
    target.current = at;
    const { signal } = request.current!;
    const run = async () => {
      busy.current = true;
      let asked: number | undefined;
      while (!signal.aborted && target.current !== undefined && target.current !== asked) {
        asked = target.current;
        const ok = await fetched(address(asked), signal, ref.current!).then(() => true, () => false);
        if (signal.aborted) break;
        drawn.current = ok ? asked : undefined;
        setFailed(!ok);
        if (ok) onDrawn?.();
      }
      busy.current = false;
    };
    if (!busy.current && at !== undefined && at !== drawn.current) void run();
  }, [at]);
  return <>
    <canvas ref={ref} width={0} role="img" aria-label={label} className={className} />
    {failed && <p role="alert" className="absolute inset-x-0 top-0 text-center text-white">{t("project.previewFailed")}</p>}
  </>;
}
