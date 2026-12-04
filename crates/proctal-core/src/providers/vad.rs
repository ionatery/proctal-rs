//! Local speech gate in front of the realtime socket. Silence is never sent (it is billed);
//! the last 300 ms before speech starts are replayed so soft word onsets survive, speech is
//! followed by 700 ms of hangover, then the buffer is committed. A segment is also committed
//! after 25 s of continuous speech so a monologue still produces captions.

use std::collections::VecDeque;

use bytes::Bytes;

use crate::AudioFrame;

/// Silence kept and replayed ahead of speech onset.
pub const PRE_ROLL_MS: u32 = 300;
/// Silence still sent after speech ends before the commit.
pub const HANGOVER_MS: u32 = 700;
/// Longest segment before a forced commit.
pub const MAX_SEGMENT_MS: u32 = 25_000;
/// Linear RMS (0.0..=1.0) at or above which a frame counts as speech. Loopback audio is
/// digitally silent when nothing plays, so this can sit near the noise floor.
pub const DEFAULT_THRESHOLD: f32 = 0.0012;
/// Floor for a microphone, which always carries room tone and hiss.
pub const MIC_THRESHOLD: f32 = 0.008;
/// The gate opens at this multiple of the measured noise floor (never below the base threshold).
const FLOOR_MARGIN: f32 = 3.0;
/// The adaptive threshold never exceeds this, so a noisy room cannot deafen the gate.
const MAX_THRESHOLD: f32 = 0.04;

/// 24 kHz mono PCM16: 48 bytes per millisecond.
const BYTES_PER_MS: usize = 48;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GateOut {
    Append(Bytes),
    Commit,
}

#[derive(Debug)]
pub struct SpeechGate {
    threshold: f32,
    /// Running estimate of the background level, learned from frames below the gate.
    floor: f32,
    pre_roll: VecDeque<(Bytes, u32)>,
    pre_roll_ms: u32,
    active: bool,
    silent_ms: u32,
    /// Audio appended since the last commit.
    buffered_ms: u32,
}

impl Default for SpeechGate {
    fn default() -> Self {
        Self::new(DEFAULT_THRESHOLD)
    }
}

impl SpeechGate {
    pub fn new(threshold: f32) -> Self {
        Self {
            threshold,
            floor: 0.0,
            pre_roll: VecDeque::new(),
            pre_roll_ms: 0,
            active: false,
            silent_ms: 0,
            buffered_ms: 0,
        }
    }

    /// True while a segment is open (speech or hangover).
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// True when audio has been appended and not yet committed.
    #[cfg(test)]
    pub fn has_uncommitted(&self) -> bool {
        self.buffered_ms > 0
    }

    fn effective_threshold(&self) -> f32 {
        self.threshold
            .max(self.floor * FLOOR_MARGIN)
            .min(MAX_THRESHOLD.max(self.threshold))
    }

    /// Falls quickly, rises slowly, so speech tails and clicks do not raise the floor.
    fn learn_floor(&mut self, rms: f32) {
        let k = if rms < self.floor { 0.2 } else { 0.02 };
        self.floor += (rms - self.floor) * k;
    }

    pub fn push(&mut self, frame: &AudioFrame) -> Vec<GateOut> {
        let ms = (frame.pcm16.len() / BYTES_PER_MS) as u32;
        let mut out = Vec::new();
        if ms == 0 {
            return out;
        }
        let open = frame.rms >= self.effective_threshold();
        if !open && !self.active {
            self.learn_floor(frame.rms);
        }
        if open {
            if !self.active {
                self.active = true;
                for (pcm, pms) in self.pre_roll.drain(..) {
                    self.buffered_ms += pms;
                    out.push(GateOut::Append(pcm));
                }
                self.pre_roll_ms = 0;
            }
            self.silent_ms = 0;
            self.buffered_ms += ms;
            out.push(GateOut::Append(frame.pcm16.clone()));
        } else if self.active {
            self.buffered_ms += ms;
            self.silent_ms += ms;
            out.push(GateOut::Append(frame.pcm16.clone()));
            if self.silent_ms >= HANGOVER_MS {
                self.active = false;
                self.silent_ms = 0;
                self.buffered_ms = 0;
                out.push(GateOut::Commit);
                return out;
            }
        } else {
            self.pre_roll.push_back((frame.pcm16.clone(), ms));
            self.pre_roll_ms += ms;
            while self.pre_roll_ms > PRE_ROLL_MS {
                if let Some((_, old)) = self.pre_roll.pop_front() {
                    self.pre_roll_ms -= old;
                } else {
                    break;
                }
            }
        }
        if self.buffered_ms >= MAX_SEGMENT_MS {
            self.buffered_ms = 0;
            out.push(GateOut::Commit);
        }
        out
    }

    /// Commits whatever is buffered (cancel, session rotation). The gate stays in its current
    /// speech state, so continuing speech simply starts the next segment.
    pub fn flush(&mut self) -> Vec<GateOut> {
        if self.buffered_ms > 0 {
            self.buffered_ms = 0;
            vec![GateOut::Commit]
        } else {
            Vec::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(tag: u8, rms: f32) -> AudioFrame {
        AudioFrame {
            speaker: crate::Speaker::Interviewer,
            pcm16: Bytes::from(vec![tag; 4800]),
            rms,
        }
    }
    fn quiet(tag: u8) -> AudioFrame {
        frame(tag, 0.0)
    }
    fn loud(tag: u8) -> AudioFrame {
        frame(tag, 0.1)
    }
    fn tags(out: &[GateOut]) -> Vec<Option<u8>> {
        out.iter()
            .map(|o| match o {
                GateOut::Append(b) => Some(b[0]),
                GateOut::Commit => None,
            })
            .collect()
    }

    #[test]
    fn silence_sends_nothing() {
        let mut g = SpeechGate::default();
        for i in 0..200 {
            assert!(g.push(&quiet(i as u8)).is_empty());
        }
        assert!(!g.is_active());
        assert!(g.flush().is_empty());
    }

    #[test]
    fn pre_roll_replays_last_300ms_only() {
        let mut g = SpeechGate::default();
        for i in 1..=6 {
            g.push(&quiet(i));
        }
        let out = g.push(&loud(99));
        // Frames 4, 5, 6 (300 ms) then the speech frame.
        assert_eq!(tags(&out), vec![Some(4), Some(5), Some(6), Some(99)]);
        assert!(g.is_active());
    }

    #[test]
    fn hangover_is_700ms_then_commit() {
        let mut g = SpeechGate::default();
        g.push(&loud(1));
        for i in 0..6 {
            let out = g.push(&quiet(10 + i));
            assert_eq!(tags(&out), vec![Some(10 + i)]);
            assert!(g.is_active());
        }
        let out = g.push(&quiet(16));
        assert_eq!(tags(&out), vec![Some(16), None]);
        assert!(!g.is_active());
        assert!(!g.has_uncommitted());
        // Silence after the commit is gated again.
        assert!(g.push(&quiet(15)).is_empty());
    }

    #[test]
    fn speech_inside_hangover_resets_it() {
        let mut g = SpeechGate::default();
        g.push(&loud(1));
        for _ in 0..6 {
            g.push(&quiet(2));
        }
        assert_eq!(tags(&g.push(&loud(3))), vec![Some(3)]);
        for _ in 0..6 {
            assert!(!g.push(&quiet(4)).contains(&GateOut::Commit));
        }
        assert!(g.push(&quiet(5)).contains(&GateOut::Commit));
    }

    #[test]
    fn continuous_speech_commits_at_25s() {
        let mut g = SpeechGate::default();
        let mut commits = Vec::new();
        for i in 0..260 {
            for o in g.push(&loud(1)) {
                if o == GateOut::Commit {
                    commits.push(i);
                }
            }
        }
        // 250 frames * 100 ms = 25 s: first commit on frame index 249, the next 250 later.
        assert_eq!(commits, vec![249]);
        assert!(g.is_active());
        // The second segment starts counting from zero.
        for i in 260..500 {
            for o in g.push(&loud(1)) {
                if o == GateOut::Commit {
                    commits.push(i);
                }
            }
        }
        assert_eq!(commits, vec![249, 499]);
    }

    /// Regression: speech played at a low system volume sits at rms 0.0012..0.006 with soft
    /// syllables below the old 0.003 gate; 500 ms of those split "What is the derivative of x"
    /// into two segments mid-sentence (a probe on real loopback audio showed commit after
    /// "What is the" and a second item starting at "of").
    #[test]
    fn quiet_speech_stays_in_one_segment() {
        let mut g = SpeechGate::default();
        let mut commits = 0;
        // loud, then nine soft frames (rms 0.0015, below the old gate), then loud again.
        for rms in [
            0.004, 0.0015, 0.0015, 0.0015, 0.0015, 0.0015, 0.0015, 0.0015, 0.0015, 0.0015, 0.004,
        ] {
            commits += g
                .push(&frame(1, rms))
                .iter()
                .filter(|o| **o == GateOut::Commit)
                .count();
        }
        assert_eq!(commits, 0);
        assert!(g.is_active());
    }

    #[test]
    fn flush_commits_open_segment_once() {
        let mut g = SpeechGate::default();
        g.push(&loud(1));
        assert_eq!(g.flush(), vec![GateOut::Commit]);
        assert!(g.flush().is_empty());
    }

    #[test]
    fn steady_noise_raises_the_gate_but_speech_still_opens_it() {
        let mut g = SpeechGate::new(MIC_THRESHOLD);
        // Constant hum at 0.012 is above the base gate: it opens once, then is learned only
        // while inactive, so feed quiet-but-below-gate frames to build a floor first.
        for _ in 0..200 {
            assert!(g.push(&frame(1, 0.006)).is_empty());
        }
        assert!(
            g.effective_threshold() > MIC_THRESHOLD,
            "floor should lift the gate"
        );
        assert!(
            g.push(&frame(2, 0.012)).is_empty(),
            "noise just above the base gate stays closed"
        );
        assert!(!g.push(&loud(3)).is_empty(), "real speech opens it");
    }
}
