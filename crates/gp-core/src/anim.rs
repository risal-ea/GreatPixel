//! Animation playback: which frames a tag plays, in what order, and time-based stepping.

use crate::sprite::{Frame, Tag, TagDirection};

/// Frame indices played for `tag` (or every frame when `None`), in playback order.
pub fn sequence(tag: Option<&Tag>, frame_count: usize) -> Vec<usize> {
    let Some(t) = tag else { return (0..frame_count).collect() };
    let (from, to) = (t.from.min(frame_count.saturating_sub(1)), t.to.min(frame_count.saturating_sub(1)));
    match t.direction {
        TagDirection::Forward => (from..=to).collect(),
        TagDirection::Reverse => (from..=to).rev().collect(),
        TagDirection::PingPong => (from..=to).chain((from + 1..to).rev()).collect(),
    }
}

/// Steps through a sequence using each frame's own duration.
#[derive(Clone, Debug, Default)]
pub struct Player {
    /// Position within the sequence (not a frame index).
    pub position: usize,
    elapsed_ms: f64,
}

impl Player {
    pub fn current(&self, seq: &[usize]) -> Option<usize> {
        seq.get(self.position.min(seq.len().saturating_sub(1))).copied()
    }

    /// Jumps to `frame` if it is part of the sequence.
    pub fn seek(&mut self, frame: usize, seq: &[usize]) {
        if let Some(p) = seq.iter().position(|&f| f == frame) {
            self.position = p;
            self.elapsed_ms = 0.0;
        }
    }

    /// Advances by `dt_ms`. Returns false when a non-looping sequence reached its end.
    pub fn advance(&mut self, dt_ms: f64, seq: &[usize], frames: &[Frame], looping: bool) -> bool {
        if seq.is_empty() {
            return false;
        }
        self.position = self.position.min(seq.len() - 1);
        self.elapsed_ms += dt_ms.max(0.0);
        loop {
            let dur = frames.get(seq[self.position]).map_or(100, |f| f.duration_ms.max(1)) as f64;
            if self.elapsed_ms < dur {
                return true;
            }
            self.elapsed_ms -= dur;
            if self.position + 1 < seq.len() {
                self.position += 1;
            } else if looping {
                self.position = 0;
            } else {
                self.elapsed_ms = 0.0;
                return false;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Rgba, sprite::FrameId};

    fn tag(from: usize, to: usize, direction: TagDirection) -> Tag {
        Tag { name: "t".into(), from, to, direction, color: Rgba::WHITE }
    }

    #[test]
    fn sequences() {
        assert_eq!(sequence(None, 3), vec![0, 1, 2]);
        assert_eq!(sequence(Some(&tag(1, 3, TagDirection::Forward)), 5), vec![1, 2, 3]);
        assert_eq!(sequence(Some(&tag(1, 3, TagDirection::Reverse)), 5), vec![3, 2, 1]);
        assert_eq!(sequence(Some(&tag(0, 3, TagDirection::PingPong)), 5), vec![0, 1, 2, 3, 2, 1]);
        assert_eq!(sequence(Some(&tag(2, 2, TagDirection::PingPong)), 5), vec![2]);
    }

    #[test]
    fn player_uses_frame_durations_and_loops() {
        let frames: Vec<_> = [100, 50].iter().enumerate().map(|(i, &d)| Frame { id: FrameId(i as u32), duration_ms: d }).collect();
        let seq = sequence(None, 2);
        let mut p = Player::default();
        assert!(p.advance(99.0, &seq, &frames, true));
        assert_eq!(p.current(&seq), Some(0));
        p.advance(2.0, &seq, &frames, true);
        assert_eq!(p.current(&seq), Some(1));
        p.advance(50.0, &seq, &frames, true);
        assert_eq!(p.current(&seq), Some(0));
        p.position = 1;
        assert!(!p.advance(1000.0, &seq, &frames, false));
        assert_eq!(p.current(&seq), Some(1));
    }
}
