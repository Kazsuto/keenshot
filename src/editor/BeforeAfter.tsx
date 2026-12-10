import { useEffect, useRef, useState } from "react";
import { type AfterArea, call } from "../commands";
import { CloseButton } from "../components/icon";
import { type Key, t } from "../i18n";
import { type Item, type Scene, isPoint } from "./annotations";

/** The place before around a note on a point, in image pixels; around a note on an area, this margin. */
const AROUND = { w: 400, h: 250 };
const MARGIN = 24;

/** Left, top, right and bottom, in pixels of an image. */
type Box = [number, number, number, number];

/** Where note `note` points, with what is around it. */
function placeOf(note: Pick<Item, "x1" | "y1" | "x2" | "y2">): Box {
  const [cx, cy] = [note.x1, note.y1];
  return isPoint(note)
    ? [cx - AROUND.w / 2, cy - AROUND.h / 2, cx + AROUND.w / 2, cy + AROUND.h / 2]
    : [Math.min(note.x1, note.x2) - MARGIN, Math.min(note.y1, note.y2) - MARGIN, Math.max(note.x1, note.x2) + MARGIN, Math.max(note.y1, note.y2) + MARGIN];
}

/** Where the fix shows after it: the area the agent gave, with the same margin as an area before; else the place
 * before at the same position relative to the image, the capture after being often larger or smaller. */
function afterOf(area: AfterArea | null, before: Box, base: { width: number; height: number }, after: { width: number; height: number }): Box {
  if (area) return [area.x - MARGIN, area.y - MARGIN, area.x + area.width + MARGIN, area.y + area.height + MARGIN];
  const [fx, fy] = [after.width / base.width, after.height / base.height];
  return [before[0] * fx, before[1] * fy, before[2] * fx, before[3] * fy];
}

/** The part `box` of `image`, kept inside it, as a PNG. */
function cut(image: CanvasImageSource & { width: number; height: number }, [left, top, right, bottom]: Box) {
  const [x, y] = [Math.min(image.width - 1, Math.max(0, Math.floor(left))), Math.min(image.height - 1, Math.max(0, Math.floor(top)))];
  const [w, h] = [Math.max(1, Math.min(image.width, Math.ceil(right)) - x), Math.max(1, Math.min(image.height, Math.ceil(bottom)) - y)];
  const canvas = new OffscreenCanvas(w, h);
  canvas.getContext("2d")!.drawImage(image, x, y, w, h, 0, 0, w, h);
  return canvas.convertToBlob();
}

type Props = {
  base: Scene["base"];
  note: Item;
  /** The note's number in the list. */
  n: number;
  /** The feedback folder the agent's capture was copied to. */
  feedback: number;
  /** Marks the note done, or opens it again. */
  onMark: () => void;
};

/**
 * A note's place before the fix beside the capture an agent joined after it: small under the note, side by side
 * and large in a dialog on a click, where the user marks the note done or opens it again. Nothing shows once the
 * feedback is no longer kept.
 */
export function BeforeAfter({ base, note, n, feedback, onMark }: Props) {
  const [urls, setUrls] = useState<[string, string] | null>(null);
  const dialog = useRef<HTMLDialogElement>(null);
  const { x1, y1, x2, y2, after, afterArea } = note;
  // The area by its values: a reply merged again gives an equal object, not the same one.
  const area = afterArea && `${afterArea.x},${afterArea.y},${afterArea.width},${afterArea.height}`;
  useEffect(() => {
    let made: string[] = [];
    let live = true;
    const before = placeOf({ x1, y1, x2, y2 });
    const shown = call("editor_feedback_image", { feedback, after })
      .then((png) => createImageBitmap(new Blob([png], { type: "image/png" })))
      .then((image) => {
        const blob = cut(image, afterOf(afterArea, before, base, image));
        image.close();
        return blob;
      });
    Promise.all([cut(base, before), shown])
      .then((blobs) => {
        made = blobs.map((blob) => URL.createObjectURL(blob));
        if (live) setUrls([made[0], made[1]]);
        else made.forEach((url) => URL.revokeObjectURL(url));
      })
      .catch((error) => {
        console.error("editor before and after:", error);
        if (live) setUrls(null);
      });
    return () => {
      live = false;
      made.forEach((url) => URL.revokeObjectURL(url));
    };
    // The place moves with the note's corners and the area after, not with its text or its state.
  }, [base, x1, y1, x2, y2, after, area, feedback]);
  if (!urls) return null;
  const pair = (large: boolean) =>
    (["editor.noteBefore", "editor.noteAfter"] as Key[]).map((key, index) => (
      <span key={key} className="flex min-w-0 flex-col gap-1">
        <img
          src={urls[index]}
          alt={t(key)}
          className={`w-full rounded-md bg-gc-fill object-contain ${large ? "max-h-[calc(100vh-170px)]" : "h-16"}`}
        />
        <span className={`text-gc-muted ${large ? "text-[12.5px]" : "text-[11px]"}`}>{t(key)}</span>
      </span>
    ));
  const done = note.state === "done";
  return (
    <>
      <button
        title={t("editor.noteCompare")}
        aria-label={`${t("editor.noteCompare")} ${n}`}
        onClick={() => dialog.current?.showModal()}
        className="grid w-full grid-cols-2 gap-1.5 rounded-md p-0.5 text-left hover:bg-gc-fill"
      >
        {pair(false)}
      </button>
      <dialog
        ref={dialog}
        aria-label={`${t("editor.noteCompare")} ${n}`}
        // A click beside the images, on the backdrop, closes it.
        onClick={(event) => event.target === dialog.current && dialog.current.close()}
        className="m-auto w-[min(1200px,calc(100vw-48px))] rounded-xl bg-gc-bg-2 p-3.5 text-gc-ink shadow-[var(--gc-sh-panel),var(--gc-edge)] backdrop:bg-black/45"
      >
        <div className="mb-3 flex items-start gap-2">
          <span className="mt-px grid size-5 shrink-0 place-items-center rounded-full text-[11px] font-bold text-white" style={{ background: note.color }}>
            {n}
          </span>
          <p className="min-w-0 flex-1 text-[13px] break-words whitespace-pre-wrap">
            {note.text}
            {note.reply && (
              <span className="mt-1 block text-[12.5px] text-gc-ink-2">
                <span className="font-[650]">{t("editor.noteReply")}</span> {note.reply}
              </span>
            )}
          </p>
          <button
            onClick={onMark}
            className={`h-7 shrink-0 rounded-full px-3 text-[13px] font-[550] ${done ? "bg-gc-fill text-gc-ink hover:bg-gc-fill-h" : "bg-gc-primary text-white hover:bg-(--gc-primary-h)"}`}
          >
            {t(done ? "editor.noteReopen" : "editor.noteDone")}
          </button>
          <CloseButton title={t("window.close")} onClick={() => dialog.current?.close()} />
        </div>
        <div className="grid grid-cols-2 gap-3">{pair(true)}</div>
      </dialog>
    </>
  );
}
