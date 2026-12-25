//! The part of the picture the film keeps, and which way up it is: the same for the whole film. It comes last, over
//! a picture whose masks and drawings are already laid.
use super::*;

/// The smallest side of a crop, unless the picture itself is smaller: Windows encodes nothing much under 48 pixels,
/// and the preview halves the film.
pub(super) const LEAST: u32 = 96;

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Reframe {
    /// Left, top, right and bottom, in source pixels. Left out, the whole picture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop: Option<[u32; 4]>,
    /// Left and right change places, before the turns.
    #[serde(default)]
    pub mirror: bool,
    /// Quarter turns, clockwise.
    #[serde(default)]
    pub turns: u8,
}

impl Reframe {
    pub fn none(&self) -> bool {
        *self == Self::default()
    }

    pub fn valid(&self, (w, h): (u32, u32)) -> bool {
        let long = |from: u32, to: u32, whole: u32| to - from >= LEAST || to - from == whole;
        let kept = |[x, y, right, bottom]: [u32; 4]| long(x, right, w) && long(y, bottom, h);
        self.inside((w, h)) && self.crop.is_none_or(kept)
    }

    /// What it keeps is in the picture, however small.
    pub fn inside(&self, (w, h): (u32, u32)) -> bool {
        let kept =
            |[x, y, right, bottom]: [u32; 4]| x < right && right <= w && y < bottom && bottom <= h;
        self.turns < 4 && self.crop.is_none_or(kept)
    }

    /// The part kept [x, y, width, height] of a picture of this size.
    pub fn area(&self, (w, h): (u32, u32)) -> [f64; 4] {
        let [x, y, right, bottom] = self.crop.unwrap_or([0, 0, w, h]);
        [x, y, right.saturating_sub(x), bottom.saturating_sub(y)].map(f64::from)
    }

    /// `size` once turned, or back: the two are the same exchange.
    pub fn turned(&self, (w, h): (u32, u32)) -> (u32, u32) {
        if self.turns % 2 == 1 {
            (h, w)
        } else {
            (w, h)
        }
    }

    /// Where a point of the part kept goes in the film. Both are shares of their sides.
    pub fn shown(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        let x = if self.mirror { 1. - x } else { x };
        match self.turns {
            1 => [1. - y, x],
            2 => [1. - x, 1. - y],
            3 => [y, 1. - x],
            _ => [x, y],
        }
    }

    /// The other way, for a part [x, y, width, height] of the film.
    pub fn back(&self, [u, v, w, h]: [f64; 4]) -> [f64; 4] {
        let [x, y, w, h] = match self.turns {
            1 => [v, 1. - u - w, h, w],
            2 => [1. - u - w, 1. - v - h, w, h],
            3 => [1. - v - h, u, h, w],
            _ => [u, v, w, h],
        };
        [if self.mirror { 1. - x - w } else { x }, y, w, h]
    }

    /// The size of the film made from a picture of this size.
    pub fn film(&self, size: (u32, u32)) -> (u32, u32) {
        let [.., w, h] = self.area(size);
        self.turned((w as u32, h as u32))
    }
}

/// Whether the film keeps this place, `area` being the part it keeps.
pub fn keeps([x, y, w, h]: [f64; 4], place: [f64; 2]) -> bool {
    (x..x + w).contains(&place[0]) && (y..y + h).contains(&place[1])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::video_project::editing::{Change, Editor};
    use serde_json::json;

    #[test]
    fn a_framing_turns_the_picture_undoes_reopens_and_never_leaves_the_source() {
        // A project written before it: the whole picture, and nothing more in its file.
        let before = json!({
            "version": 1, "revision": 1, "source": SOURCE, "sha256": ([0; 32]), "size": [321, 180],
            "duration": 100, "audio": [], "cuts": [], "masks": [], "silence": [], "outputScale": 1.0
        });
        let project: Project = serde_json::from_value(before.clone()).unwrap();
        project.timeline().unwrap();
        assert_eq!(project.film(), (321, 180));
        assert_eq!(serde_json::to_value(&project).unwrap(), before);

        let mut editor = Editor::new(&project);
        let mut apply = |project: &Project, change| editor.apply(project, change);
        let framing = Reframe {
            crop: Some([1, 20, 101, 140]),
            mirror: true,
            turns: 1,
        };
        let framed = apply(&project, Change::Reframe(framing.clone())).unwrap();
        assert_eq!(framed.film(), (120, 100));
        let reopened: Project =
            serde_json::from_slice(&serde_json::to_vec(&framed).unwrap()).unwrap();
        assert_eq!(reopened, framed);
        let undone = apply(&framed, Change::Undo).unwrap();
        assert!(undone.reframe.none());
        assert_eq!(apply(&undone, Change::Redo).unwrap().reframe, framing);

        for (crop, turns) in [
            (None, 4),
            (Some([0, 0, 322, 180]), 0),
            (Some([0, 0, 321, 181]), 0),
            (Some([100, 0, 100, 180]), 0),
            (Some([200, 0, 100, 180]), 0),
            (Some([0, 0, 95, 180]), 0),
            (Some([u32::MAX, 0, u32::MAX, 180]), 0),
        ] {
            let mut hostile = project.clone();
            hostile.reframe = Reframe {
                crop,
                turns,
                mirror: false,
            };
            assert!(hostile.timeline().is_err(), "{crop:?} {turns}");
        }

        // One byte a pixel would do: 0 1 2 over 3 4 5.
        let pixels: Vec<u8> = (0..6).flat_map(|n| [n; 4]).collect();
        for (mirror, turns, expected) in [
            (false, 0, [0, 1, 2, 3, 4, 5]),
            (true, 0, [2, 1, 0, 5, 4, 3]),
            (false, 1, [3, 0, 4, 1, 5, 2]),
            (false, 2, [5, 4, 3, 2, 1, 0]),
            (false, 3, [2, 5, 1, 4, 0, 3]),
            (true, 1, [5, 2, 4, 1, 3, 0]),
        ] {
            let framing = Reframe {
                crop: None,
                mirror,
                turns,
            };
            let (whole, film) = (framing.area((3, 2)), framing.film((3, 2)));
            let turned = media::resample(
                &pixels,
                (3, 2),
                framing.area((3, 2)),
                whole,
                film,
                &framing,
                false,
            )
            .unwrap();
            let turned: Vec<_> = turned.iter().step_by(4).copied().collect();
            assert_eq!(turned, expected, "{mirror} {turns}");
        }
    }
}
