# KeenShot project format

A KeenShot project (`.keenshot`) keeps an annotated image so that it opens again in the editor with every annotation still editable. The editor saves one with **Save the project** (`Ctrl+Alt+S`); **Open a file in the editor** in the tray menu, a double-click on the file once KeenShot is installed, and `keenshot --edit <file>` (with the standalone installer and its folder on your `Path`) open it.

This document describes version 1, the only one KeenShot writes and reads.

## File

A project is one UTF-8 JSON object. Images inside it are PNG files written as `data:image/png;base64,…` URLs. Positions and sizes of the image are in pixels of the image, origin at its top-left corner, x to the right and y down.

| Field | Type | Meaning |
| --- | --- | --- |
| `keenshot` | number | Format version: `1`. A file with another value is refused. |
| `width`, `height` | number | Size of the image, in pixels. Informative: the size read from `image` wins. |
| `image` | string | The image under the annotations, as a PNG data URL. A crop, a cut, a turn, a resize or a joined image is already part of it. |
| `scale` | number | The screen scale the annotations' sizes are drawn at (`1` for 100 %, `1.5` for 150 %). A stroke `size` of 4 is drawn 4 × `scale` image pixels wide. |
| `items` | array | The annotations, bottom to top. See below. |
| `pictures` | object | The pictures of `image` annotations, as PNG data URLs, keyed by their `src` number. |
| `look` | object or `null` | The background around the image (see "Look"), or `null` for none. |
| `lookScale` | number | The scale the look's lengths are drawn at. |
| `feedback` | number | The feedback the project's notes were last sent to (the folder `%APPDATA%\app.keenshot\feedback\<feedback>`), `0` (the default) before they were ever sent. When that folder still exists, the editor reads the agents' replies from it. |

## Annotations

Each entry of `items` has every field below. A field a kind does not use keeps its default and is ignored. When KeenShot reads a project, a missing field takes its default and an entry of an unknown `kind` is left out, so a file written by hand needs only the fields it sets.

| Field | Type | Meaning |
| --- | --- | --- |
| `kind` | string | `rect`, `rectf` (filled rectangle), `ell`, `ellf` (filled ellipse), `line`, `arrow`, `path`, `pencil`, `hl` (highlighter), `text`, `bubble` (callout), `count` (counter), `emoji`, `mask` (redaction), `spot` (spotlight), `zoom` (magnifier), `image`, `note` (a numbered feedback note) or `measure` (a line labelled with its length in pixels of the image). |
| `id` | number | Unique in the project. |
| `color` | string | CSS colour, `#rrggbb` or `#rrggbbaa`. |
| `x1`, `y1`, `x2`, `y2` | number | Two corners of a box, or the two ends of a line, an arrow or a measure. The top-left of a text; the centre of a callout or a counter. A note marks a point when both corners are equal, an area otherwise. A text whose `x2` is greater than `x1` has a block `x2 - x1` pixels wide, its lines wrapping at the spaces, or inside a word too long for it; with `x2` equal to `x1` (the default) the block hugs the lines typed. |
| `bubbleWidth` | number | Optional callout width in image pixels, including padding. A missing or nonpositive width fits the text automatically. Legacy callouts keep their original fit regardless of `x2` and `y2`. |
| `rot` | number | Turn about the centre, in radians: rectangles, ellipses, texts, emojis and images. |
| `size` | number | Stroke width or font size, in logical pixels (see `scale`). The side of an emoji or a magnifier; the diameter of a note's numbered disc. |
| `value` | number | Strength of a redaction (1 to 10), darkness of a spotlight (10 to 90), magnification of a magnifier, border of a callout, first number of a counter. |
| `style` | string | Arrow style (`straight`, `curved`, `double`, `thin`), text style (`standard`, `mono`, `outline`, `box`, `pill`, `monobox`, `fill`), redaction mode (`pixels`, `blur`, `safe`, `black`) or spotlight shape (`rect`, the default, or `ellipse`; any other value reads as `rect`). |
| `corner` | number | Corners of a rectangle or a callout: `0` sharp, `1` rounded, `2` round. |
| `bend` | number | How far the middle of an arrow is pushed sideways, in pixels. |
| `tx`, `ty` | number | Where a callout points. |
| `points` | array | The points `{ "x": …, "y": … }` of a path, a pencil line or a highlighter line. A highlighter band has two, the middles of its left and right sides, and `size` for its height. |
| `text` | string | The text of a text, a callout or the emoji itself. The text of a note, which is not drawn on the image. |
| `closed` | boolean | A path joins its last point to its first. |
| `fill` | boolean | A path is filled. |
| `letters` | boolean | A counter shows letters instead of numbers. |
| `src` | number | The picture of an `image` annotation: a key of `pictures`. |
| `bold`, `italic`, `underline`, `strike` | boolean | How a text or a callout is written, the whole block. `bold` defaults to `true`, the others to `false`. |
| `align` | string | Where the lines of a text or a callout sit in its block: `left` (the default), `center` or `right`. |
| `font` | string | The typeface of a text or a callout: `Segoe UI` (the default), `Arial`, `Georgia`, `Times New Roman`, `Consolas`, `Segoe Print`, `Ink Free`, `Comic Sans MS` or `Impact`; any other name reads as `Segoe UI`. The `mono` and `monobox` text styles keep their own monospaced typeface. |
| `shadow` | boolean | A drop shadow under the annotation, `false` by default. Ignored by `mask`, `spot` and `zoom` items and by a text in the `monobox` style, which keep their own look. |
| `state` | string | A note is `open` (the default) or `done`. |
| `reply` | string | The reply an agent gave to a note, `""` (the default) for none. |
| `after` | number | The capture an agent took after fixing a note, `0` (the default) for none. |
| `afterArea` | object | Where the fix shows in that capture, `{ "x", "y", "width", "height" }` in its pixels; `null` (the default) when the agent did not say. |

Spotlights share one darkness, each keeping its own shape, and counters one first number and one numbering: the editor applies the change of one to all of them.

A note's number is not stored: it is the note's rank among the notes of `items`, from 1, so the numbering stays continuous when a note is deleted. KeenShot 0.2.3 and earlier leave notes out, like any unknown `kind`.

A measure's label is not stored: it is the distance between its ends, rounded to the pixel. KeenShot 0.3.1 and earlier leave measures out.

## Look

`look` is the background panel's setting, `null` when the image has none. A field missing from it, of the wrong type or not in its list takes the value of the default look; a number is rounded and brought within its range.

| Field | Type | Meaning |
| --- | --- | --- |
| `fill` | object | `{ "kind": "gradient", "index": n }` (one of the built-in gradients), `{ "kind": "custom", "shape": "…", "stops": ["#rrggbb", …] }` (a gradient of 2 to 5 colours, see below), `{ "kind": "color", "color": "#rrggbb" }` (or `#rrggbbaa` with its opacity), `{ "kind": "transparent" }`, `{ "kind": "wallpaper" }` (the Windows wallpaper of the PC that opens the project) or `{ "kind": "picture", "id": "…" }` (a picture added on the PC that saved the project; elsewhere the background stays empty). |
| `padding` | number | Room between the edge of the image and the capture, 0 to 200. |
| `inset` | number | A plain band around the capture, 0 to 200. |
| `insetColor` | string or `null` | Its colour; `null` takes the colour found on the capture's edges. |
| `radius` | number | Radius of the outer corners, 0 to 50. |
| `shadow` | string | `none`, `spread` or `hug`. |
| `opacity` | number | Shadow opacity, 20 to 100. |
| `effect` | string | `none`, `blur` or `grain`, on the background. |
| `strength` | number | Strength of the effect, 1 to 10. |
| `align` | number | Where the capture sits when the format leaves room: 0 to 8, row by row, 4 in the middle. |
| `balance` | boolean | Trims the capture's own plain border to the same width on every side. |
| `format` | string | Width to height of the result: `auto`, `16:9`, `4:3`, `1:1`, `4:5`, `9:16` or `1.91:1`. |
| `device` | string | A frame around the capture: `none` (the default), `windows`, `macos`, `browser` (windows with a title bar), `laptop`, `monitor`, `phone` or `tablet`. With a frame, `inset`, `radius` and `balance` are ignored and the shadow follows the frame's outline. |
| `deviceTheme` | string | The frame's finish: `light` (the default) or `dark`. |
| `tilt` | string | The frame and the capture turned in 3D: `none` (the default), `left` or `right` (that side goes back by 18° about the vertical middle), `back` (the top goes back by 20° about the horizontal middle) or `iso` (laid flat at the isometric angles, the top edge rising to the right). |

Lengths are logical pixels, multiplied by `lookScale`.

A `custom` gradient's `shape` places its colours; it has no other setting. `stops` holds 2 to 5 colours, `#rrggbb` or `#rrggbbaa`. A shape not in this list, or a wrong count or colour, gives the default background, as does an older KeenShot that does not know `custom`.

| `shape` | Drawing |
| --- | --- |
| `vertical` | Linear, top to bottom. |
| `diagonal` | Linear, top left to bottom right (135°). |
| `radial` | Circle from the centre to the farthest corner. |
| `corner` | Circle from (20 %, 15 %) of the image to the farthest corner. |
| `conic` | Around the centre, from 200°, the first colour repeated at the end so there is no seam. |
| `mesh` | The first colour fills the image; each next one is a spot at (15 %, 20 %), (85 %, 25 %), (70 %, 90 %) and (20 %, 85 %), fading to the same colour at alpha 0 over 55 % of the distance to the farthest corner. |

A window frame's screen is the capture itself, under its title bar, its bottom corners rounded with the frame's. The other frames have a screen of fixed proportions, the smallest that holds the whole capture: 16:10 for `laptop`, 16:9 for `monitor`, 9:19.5 for `phone` and 3:4 for `tablet`, the last two lying down when the capture is wider than tall. The capture sits in the middle of that screen, never cropped except by the rounded corners of a phone's or a tablet's screen, and the rest of the screen takes the colour of `insetColor`, or the colour found on the capture's edges. A phone's camera island is drawn over the top of the screen. An older KeenShot ignores `device` and `deviceTheme`, and shows the capture without its frame.

A tilt is drawn on the whole front, the frame, the capture and its annotations, painted flat, then laid tilted in the place the flat frame had, as large as fits: `left`, `right` and `back` in perspective, the eye 1.6 times the frame's longer side away and the near edge keeping its size; `iso` scaled to fit. The shadow is cast by the tilted outline. An older KeenShot ignores `tilt` and shows the capture flat.

## Video project marks (Studio development builds only)

A video project is a folder, separate from the `.keenshot` file above. Its `project.json` can hold the moments marked during the recording.

| Field | Type | Meaning |
| --- | --- | --- |
| `marks` | array | Up to 1,000 times in `source.mp4`, in units of 100 ns, each one the start of the marked picture. They increase, without duplicates, from `0` to less than `duration`. Cuts don't change them. Left out when there are none. |

A project without `marks` opens with none. A build older than this field refuses a project that has it.

An item of `zooms` can follow the pointer recorded in `gestures.jsonl`, described below. The project stores how it follows, never where it goes.

| Field | Type | Meaning |
| --- | --- | --- |
| `follow` | object | The frame starts around `center`, moved towards the pointer as `sensitivity` asks, then goes with the pointer. It needs `gestures` and goes when they are erased. Left out, the frame stays around `center`. |
| `follow.sensitivity` | number | In percent, 0 to 100: `100` keeps the pointer in the middle, `0` only moves the frame when the pointer comes near its edges. |
| `follow.softness` | number | In percent, 0 to 100: how long each move of the frame takes. |

KeenShot suggests zooms over the marks and the double clicks found in `gestures.jsonl`, described below. It works them out each time the project opens and stores none of them, only the moments already answered.

| Field | Type | Meaning |
| --- | --- | --- |
| `settled` | array | Up to 2,000 times in `source.mp4`, in units of 100 ns: the marks and the first presses of double clicks whose suggestion was accepted or refused, or that a zoom already showed. They increase, without duplicates, from `0` to less than `duration`. It needs `gestures` and goes when they are erased. Left out when there are none. |

A build older than this field refuses a project that has it.

## Video project pointer (Studio development builds only)

A recording can keep where the pointer went in `gestures.jsonl`, beside `source.mp4`. When its picture was filmed without a pointer, `project.json` says how to draw one from it.

| Field | Type | Meaning |
| --- | --- | --- |
| `gestures` | array | The SHA-256 of `gestures.jsonl`, as 32 numbers. Left out when there is no such file. |
| `pointer` | object | Only in a film whose picture has no pointer. It needs `gestures`. Left out otherwise. |
| `pointer.scale` | number | Pixels of the film for one pixel of the screen at 100 %, from 0.01 to 10: `1.5` for a screen at 150 % filmed at its own size. |
| `pointer.look` | object | What the edit changed. Left out when nothing did. A field missing from it takes its default. |
| `pointer.look.light` | boolean | A light body with a dark edge, instead of the opposite. `false` by default. |
| `pointer.look.size` | number | In percent of the standard size on that screen, 25 to 400. `100` by default. |
| `pointer.look.steady` | boolean | One speed along the same path between two clicks or two rests, through its real place every 5 seconds. `false` by default. |
| `pointer.look.smoothing` | number | In percent, 0 (the default) to 100: how much the path is averaged. |
| `pointer.look.hide` | boolean | Faded out after 2 seconds without a move. `false` by default. |
| `pointer.look.press` | boolean | Smaller while a button is held. `true` by default. |
| `pointer.look.halo` | boolean | A disc that follows it. `false` by default. |
| `pointer.look.wave` | boolean | A ring that grows from each click. `false` by default. |
| `pointer.look.color` | array | Red, green and blue of the halo and the wave, 0 to 255. `[255,214,10]` by default. |
| `pointer.look.duration` | number | How long a wave lasts, 100 to 2000 ms. `450` by default. |
| `pointer.look.eased` | boolean | The wave starts fast and slows down. `true` by default. |
| `pointer.look.blur` | number | In percent of the time between two pictures, 0 (the default) to 100: how long a trail each picture of the film or the GIF shows. |
| `pointer.look.click` | boolean | A sound at each click, in the film only. `false` by default. |

Each line of `gestures.jsonl` is a compact JSON array of 128 bytes at most: a time in `source.mp4`, in units of 100 ns, then what happened. Times never decrease.

- `[0,[640,360,"Arrow","Move"]]`: the pointer is at this pixel of the film, with this shape (`Arrow`, `Hand`, `Text` or `Cross`). The last value is `"Move"`, or `{"Down":"Left"}`, `{"Up":"Left"}` or `{"Click":"Left"}`, with `Left`, `Right` or `Middle`.
- `[5000000,null]`: it left the film, or KeenShot stopped following it. It is not drawn until the next line.

A project without `pointer` opens as before, with whatever its picture shows. A build older than this field refuses a project that has it.

## Video project drawings (Studio development builds only)

The drawings made over a recording are not in the picture of `source.mp4`. The `project.json` of a video project says when each one shows, and `drawings.bin`, beside it, holds what it looks like. KeenShot composes them for the preview and the export, under the masks and the zoom: a mask hides everything, drawings included.

| Field | Type | Meaning |
| --- | --- | --- |
| `drawings` | array | Up to 1,000 objects, from the back to the front. Left out when there are none. |
| `drawings[].span` | object | `start` and `end` in `source.mp4`, in units of 100 ns: from `start`, up to `end` not included. Cuts don't change them. |
| `drawings[].picture` | string | The SHA-256 of its record in `drawings.bin`, in 64 lowercase hexadecimal digits. |
| `drawings[].enter`, `drawings[].exit` | number | How long it takes to appear and to go away, inside `span`, in units of 100 ns. Together, no longer than `span`. Left out when 0. |
| `drawingsHidden` | boolean | `true` keeps every drawing out of the preview and the exports. Left out when `false`. |

`drawings.bin` is a sequence of up to 100,000 records, 1 GiB in all. Each one starts with the 32 bytes of the SHA-256 of its body and the length of that body, an unsigned 32-bit little-endian integer. The body follows. It is one of three things:

- **A picture that was pasted, or a background:** a PNG and nothing else. The project keeps a pasted picture once, however many times its drawing is moved or resized. KeenShot reduces it to fit the film before it keeps it. For a background, see "Video project background" below.
- **A drawing:** the length of its shape, an unsigned 32-bit little-endian integer, the shape, then the picture the film shows, a transparent PNG.
- **An added sound:** see "Video project sounds" below.

The shape is UTF-8 JSON, 2 MiB at most:

| Field | Type | Meaning |
| --- | --- | --- |
| `at` | array | Left, top, width and height of the picture, in pixels of the film. It stays inside the film, and the PNG has exactly that size. |
| `scale` | number | What the sizes of the item are multiplied by. Above 0, up to 100. |
| `pasted` | string | For the kind `image` only: the SHA-256 of the pasted picture's record, in 64 lowercase hexadecimal digits. |
| `item` | object | An annotation as in `items` above, of the kind `pencil`, `hl`, `arrow`, `rect`, `rectf`, `ell`, `ellf`, `text`, `image`, `count`, `mask`, `zoom` or `spot`. Its positions are in pixels of the film. |

Three kinds change the film under them, between `x1`, `y1` and `x2`, `y2`. Their `value` is required:

| Kind | Effect | `value` |
| --- | --- | --- |
| `mask` | Mosaic | Strength, from 1 to 10 |
| `zoom` | Loupe | Magnification, from 1 to 10 |
| `spot` | Spotlight | Darkness around it in percent, from 0 to 100 |

Their `style` is ignored: a `mask` is always a mosaic, even with `black` or `safe`, and a `spot` is always a rectangle. Only a mask of the film hides something.

KeenShot applies them in this order, whatever their place in `drawings`, to the film once its masks are on it, and before the other drawings. A loupe never shows what a mask hides, nor another loupe. All the spotlights of an instant share one veil.

A PNG has sides of 8,192 pixels at most and 33,554,432 pixels in all. It takes at most 4 bytes for each of its pixels, plus 1 MiB.

A record never changes: a drawing that is moved or recoloured gets a new one. When two records have the same SHA-256, the last one counts: it replaces one that was damaged. Saving a project keeps only the records it needs. When the file is full, the draft drops the records that neither the film nor an undo needs. The sounds share this file and its limits with the drawings.

A project opens without a drawing whose record is missing, damaged or outside these limits, and KeenShot says so. A project without `drawings` opens with none. A build older than one of these fields refuses a project that has it.

## Video project sounds (Studio development builds only)

The `project.json` of a video project can add music and voices to the film. What they play is in `drawings.bin`, described above. `source.mp4` doesn't change.

| Field | Type | Meaning |
| --- | --- | --- |
| `sounds` | array | Up to 100 objects. They can overlap. Left out when there are none. |
| `sounds[].at` | number | The moment of `source.mp4` it starts with, in units of 100 ns, from `0` to less than `duration`. If a cut removes that moment, the sound starts at the join. |
| `sounds[].sound` | string | The SHA-256 of its record in `drawings.bin`, in 64 lowercase hexadecimal digits. |
| `sounds[].total` | number | How long the whole sound is, in units of 100 ns, up to 30 minutes. |
| `sounds[].start`, `sounds[].length` | number | The part of it that plays, inside `total`, in units of 100 ns. |
| `sounds[].percent` | number | Its level, a whole percent from 0 to 200. |
| `sounds[].enter`, `sounds[].exit` | number | How long it takes to fade in and to fade out, in units of 100 ns. Together, no longer than `length`. Left out when `0`, the default. |
| `sounds[].under` | number | For a voice: what is left of the music while it plays, a whole percent from 0 to 100. Left out for music. |
| `dips` | array | Passages where the music goes down. They can overlap. They count towards the 4,096 edits of a project. Left out when there are none. |
| `dips[].span` | object | `start` and `end` in `source.mp4`, in units of 100 ns. Cuts don't change them. |
| `dips[].percent` | number | What is left of the music, a whole percent from 0 to 100. |

A sound starts with its moment of the source, then plays at its own speed until its `length`, or the end of the film: cuts and speeds after its start change nothing in it. The music, which is every sound without `under`, takes 0.3 seconds to go down before a passage and as long to come back after it. Where several passages or voices meet, the lowest level counts.

KeenShot adds these sounds to the tracks of the source. A silence of the film cuts them too. The muted passage of a speed cuts only the sound of the source. The sum is limited once, at the end.

A sound's record is decoded: the 3 bytes `PCM`, one byte for the number of channels, `1` or `2`, then the samples at 48 kHz, signed 16-bit little-endian integers, the two channels interleaved.

A project opens without a sound whose record is missing or damaged, and KeenShot says so. A project without `sounds` and `dips` plays its own sound. A build older than these fields refuses a project that has them.

## Video project voices (Studio development builds only)

The `project.json` of a video project can make voices cleaner and suggest silences to cut. Neither changes `source.mp4` nor a record of `drawings.bin`: KeenShot computes the cleaner voice each time it plays or exports the film.

| Field | Type | Meaning |
| --- | --- | --- |
| `audio[].clean`, `sounds[].clean` | object | What KeenShot measured in the voice of a track or of an added sound. Left out for a voice that plays as it was recorded. |
| `clean.noise` | array | The steady noise in 93 bands, from low to high, as whole tenths of a decibel from 0 to 2,000. Empty when there is none. |
| `clean.reduce` | boolean | `true` takes that noise down, by 18 dB at most. Always `false` when `noise` is empty. |
| `clean.percent` | number | What brings the voice to -16 LUFS, a whole percent from 10 to 1,000. |
| `clean.level` | boolean | `true` applies `clean.percent`, on top of the level of the track or of the sound. |
| `pauses` | array | Up to 1,000 objects with `start` and `end` in `source.mp4`, in units of 100 ns, from `0` to `duration`, in order and without overlap. Only a suggestion: they don't change the film. One that is accepted becomes a cut, one that is refused is removed. They all go when `waits` do. Left out when there are none. |

A muted passage is silent before the voice is cleaned, and stays so after: nothing of it reaches the sound around it.

A project without these fields plays as before. A build older than them refuses a project that has them.

## Video project framing (Studio development builds only)

The `project.json` of a video project can say which part of the picture the film keeps, and which way up. It is the same for the whole film. `source.mp4` doesn't change: it still shows the rest.

| Field | Type | Meaning |
| --- | --- | --- |
| `reframe` | object | Left out when the film keeps the whole picture as it was recorded. |
| `reframe.crop` | array | Left, top, right and bottom of the part kept, in whole pixels of `source.mp4`. It stays inside the picture. Each side is at least 96 pixels long, or as long as the picture's. Left out for the whole picture. |
| `reframe.mirror` | boolean | `true` swaps left and right. `false` by default. |
| `reframe.turns` | number | Quarter turns clockwise, 0 (the default) to 3. |

KeenShot applies it over the masks, the pointer and the drawings: the crop first, then the zoom, inside the part kept, then `mirror`, then `turns`. Only the background below comes after it.

A project without `reframe` opens with the whole picture. A build older than this field refuses a project that has it.

## Video project background (Studio development builds only)

The `project.json` of a video project can give the film a format, a background and a margin. They are the same for the whole film. Every field of `backdrop` is required, except `picture` and `paint`.

| Field | Type | Meaning |
| --- | --- | --- |
| `backdrop` | object | Left out when nothing surrounds the film. |
| `backdrop.format` | string | `auto` for the size of the film as `reframe` leaves it, or `16:9`, `1:1` or `9:16`. These keep its shorter side, or less so that no side is longer than 4,096 pixels. Both sides are even. |
| `backdrop.cover` | boolean | `false` shows the film whole in its room, which is all but the margin and the band. `true` fills that room: what goes past it is left out. |
| `backdrop.align` | number | Where the film is in its room, or with `cover` the part it keeps: 0 to 8, row by row from the top left. |
| `backdrop.padding`, `backdrop.inset` | number | The width of the margin, then of a plain band around the film, 0 to 200. |
| `backdrop.insetColor` | array | Red, green and blue of the band, 0 to 255. |
| `backdrop.radius` | number | Radius of the outer corners, 0 to 50. Inside a band, the corners of the film follow the same curve: their radius is this one less the width of the band. |
| `backdrop.shadow` | string | `none`, `spread` or `hug`. |
| `backdrop.opacity` | number | Opacity of the shadow in percent, 20 to 100. |
| `backdrop.picture` | string | The SHA-256 of the background in `drawings.bin`, in 64 lowercase hexadecimal digits: a PNG and nothing else. It covers the whole film from its centre, whatever its shape. Left out, the background is the film itself, blurred. |
| `backdrop.blur` | number | How much the film is blurred when it is its own background, 1 to 10. |
| `backdrop.paint` | any | The settings that painted `picture`, for the panel that opens it again: 4,096 bytes at most. The film never depends on them. |
| `zooms[].whole` | boolean | `true` enlarges what surrounds the film too. Left out when `false`: only the film grows, in its place. |

Lengths are in pixels of a film whose shorter side is 1,080, and follow the size of the film.

KeenShot draws the background last, from the film as it shows: masked, cropped and cut. A blurred background has nothing that the film hides or leaves out.

A project whose background is missing or damaged opens with the film blurred in its place, and KeenShot says so. A project without `backdrop` opens with the film alone. A build older than these fields refuses a project that has them.

`profile`, beside `backdrop`, is the id of the video profile the look came from: 1 to 64 ASCII letters, digits or dashes. Left out when the film has none. KeenShot only uses it to say that the film has changed since. The project never holds the name or the settings of the profile, and the film never depends on it: a profile that is gone, or an id from another PC, changes nothing. A build older than this field refuses a project that has it.

## Video project guide (Studio development builds only)

The `project.json` of a video project can hold a step by step guide made from the clicks of the recording. The film never depends on it.

| Field | Type | Meaning |
| --- | --- | --- |
| `guide` | object | Left out until the user makes one. It goes when `gestures` are erased. |
| `guide.title` | string | Up to 200 characters. Can be empty. |
| `guide.steps` | array | Up to 200 objects, in the order of `at`. |
| `guide.steps[].at` | number | The moment of `source.mp4` it shows, in units of 100 ns, from `0` to less than `duration`, each one later than the one before. |
| `guide.steps[].text` | string | Up to 1,000 characters. Can be empty. |
| `guide.steps[].frame` | array | Left, top, right and bottom of its picture, in whole pixels of `source.mp4`, under the same limits as `reframe.crop`. Left out, the picture is around the click. |

KeenShot keeps no picture: it makes each one from the film when it shows or exports the guide, with its masks, its pointer, its drawings and its `reframe`, without its zooms and its background. A picture never goes past the part the film keeps. It shows the whole of that part, whatever its `frame`, when a mask hides the click, the film leaves it out, or the step was made from a mark removed since: nothing then tells where the click was. A step whose moment is cut stays in the project, and the guide goes without it.

A project without `guide` opens with none. A build older than this field refuses a project that has it.

## Video project exports (Studio development builds only)

The `project.json` of a video project can keep how its exports are made. The film, its preview and its source never depend on it. Every field of `movie` and `gif` is required.

| Field | Type | Meaning |
| --- | --- | --- |
| `movie` | object | For an MP4. Left out until the user changes one of its settings, or saves or chooses a video profile. |
| `movie.size` | string or object | `"source"` for the size of the film. `{ "lines": 720 }`, `1080` or `2160` for its shorter side in pixels. `{ "percent": 25 }`, `50` or `75` for a share of it. |
| `movie.rate` | object | `{ "quality": "high" }`, `"medium"` or `"low"` for a steady quality, up to a bit rate that follows the size and the frames per second: at least 2 Mbit/s for high. `{ "kbps": 2500 }` for a fixed one, 100 to 100,000. The sound comes on top. |
| `movie.fps` | number or null | Frames per second, 1 to 120. `null` for those of the film. |
| `gif` | object | For a GIF. Left out in the same way: the export then follows the preferences. |
| `gif.fps` | number | Frames per second, 5 to 30. |
| `gif.width` | number | Width in pixels, 0 for that of the film. |
| `gif.optimize` | boolean | Pixels that stay the same are left out of the next frame. |
| `gif.quality` | number | Care given to the colours, 1 to 100. |

An export is never larger or faster than the film, whatever these fields ask for, and a smaller size leaves at least 48 pixels to its shorter side. Both sides of an MP4 are even.

A project without these fields opens as before. A build older than these fields refuses a project that has them.

## Video project speeds (Studio development builds only)

The `project.json` of a video project can play passages faster or slower. `source.mp4` doesn't change, and every other time in the project stays on its clock.

| Field | Type | Meaning |
| --- | --- | --- |
| `speeds` | array | Passages in the order they start, without overlap. They count, with the cuts, zooms, masks, silences and `dips`, towards the 4,096 edits of a project. Left out when there are none. |
| `speeds[].span` | object | `start` and `end` in `source.mp4`, in units of 100 ns, from `0` to `duration`. |
| `speeds[].percent` | number | Whole percent of the recorded speed, 25 to 1,600: `200` plays twice as fast. |
| `speeds[].muted` | boolean | `true` leaves out all the sound of the passage. `false` by default: voices then keep their pitch. |
| `speeds[].enter`, `speeds[].exit` | number | How much of the passage it takes to reach that speed, then to come back to the recorded one, in units of 100 ns. Together, they never exceed the length of `span`. Left out when `0`, the default. |

A cut inside a passage takes nothing from its speed. The entry and exit of a zoom or a drawing are also times in `source.mp4`: they go by at the speed of their passage.

`enter` and `exit` each play in 32 equal parts of the source, at a constant speed within each part. In part `n`, from `0` to `31` counted from the edge of the passage, the speed is `(percent / 100) ^ ((n + 0.5) / 32)`.

KeenShot looks for waits to speed up when asked, and stores where they are.

| Field | Type | Meaning |
| --- | --- | --- |
| `waits` | array | Up to 1,000 objects with `start` and `end`, in units of 100 ns, from `0` to `duration`, in order and without overlap. Only a suggestion: they don't change the film. One that is refused is removed, and all go when the gestures are erased, a track is shifted or a muted track plays again. Left out when there are none. |

A project without `speeds` plays as it was recorded. A build older than `speeds`, `enter`, `exit` or `waits` refuses a project that has it.

## Example

```json
{
  "keenshot": 1,
  "width": 640,
  "height": 400,
  "image": "data:image/png;base64,iVBORw0KGgo…",
  "scale": 1.5,
  "items": [
    { "kind": "arrow", "id": 1, "color": "#ff4f8b", "x1": 80, "y1": 60, "x2": 300, "y2": 180, "rot": 0, "size": 4, "value": 0, "style": "straight", "corner": 0, "bend": 0, "tx": 80, "ty": 60, "points": [], "text": "", "closed": false, "fill": false, "letters": false, "src": 0 },
    { "kind": "text", "id": 2, "color": "#ff4f8b", "x1": 320, "y1": 190, "x2": 320, "y2": 190, "size": 32, "style": "standard", "text": "Here" }
  ],
  "pictures": {},
  "look": null,
  "lookScale": 1.5
}
```

The second annotation leaves out the fields it does not need; they take their defaults when the project opens.
