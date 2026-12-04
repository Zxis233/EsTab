use crate::{PenAngles, Sample};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Tool {
    Pen,
    Eraser,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Phase {
    Hover,
    Down,
    Move,
    Up,
    Leave,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PenFrame {
    pub phase: Phase,
    pub tool: Tool,
    pub x: u16,
    pub y: u16,
    pub pressure: u16,
    pub angles: Option<PenAngles>,
}

impl PenFrame {
    fn at(phase: Phase, tool: Tool, sample: Sample) -> Self {
        let pressure = match phase {
            Phase::Down | Phase::Move => sample.pressure,
            _ => 0,
        };
        Self {
            phase,
            tool,
            x: sample.x,
            y: sample.y,
            pressure,
            angles: sample.angles,
        }
    }

    fn as_phase(self, phase: Phase) -> Self {
        Self {
            phase,
            pressure: 0,
            angles: None,
            ..self
        }
    }

    fn contacting(self) -> bool {
        matches!(self.phase, Phase::Down | Phase::Move)
    }
}

#[derive(Default)]
pub struct PenState {
    last: Option<PenFrame>,
}

impl PenState {
    pub fn update(&mut self, sample: Sample, eraser_held: bool) -> Vec<PenFrame> {
        if !sample.in_range {
            return self.reset();
        }
        let desired = if eraser_held { Tool::Eraser } else { Tool::Pen };
        let mut frames = Vec::new();
        if let Some(last) = self.last.filter(|frame| frame.contacting()) {
            if sample.contact {
                self.emit(&mut frames, PenFrame::at(Phase::Move, last.tool, sample));
                return frames;
            }
            self.emit(
                &mut frames,
                PenFrame {
                    angles: sample.angles,
                    ..last.as_phase(Phase::Up)
                },
            );
        }

        if let Some(last) = self.last.filter(|frame| frame.tool != desired) {
            self.emit(&mut frames, last.as_phase(Phase::Leave));
            self.last = None;
        }

        if self.last.is_none() || !sample.contact {
            let hover = PenFrame::at(Phase::Hover, desired, sample);
            if self.last.is_none_or(|last| {
                last.x != hover.x || last.y != hover.y || last.angles != hover.angles
            }) {
                self.emit(&mut frames, hover);
            }
        }
        if sample.contact {
            self.emit(&mut frames, PenFrame::at(Phase::Down, desired, sample));
        }
        frames
    }

    pub fn reset(&mut self) -> Vec<PenFrame> {
        let Some(last) = self.last.take() else {
            return Vec::new();
        };
        let mut frames = Vec::with_capacity(2);
        if last.contacting() {
            frames.push(last.as_phase(Phase::Up));
        }
        frames.push(last.as_phase(Phase::Leave));
        frames
    }

    fn emit(&mut self, frames: &mut Vec<PenFrame>, frame: PenFrame) {
        self.last = Some(frame);
        frames.push(frame);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(contact: bool) -> Sample {
        Sample {
            in_range: true,
            contact,
            x: 200,
            y: 150,
            pressure: 16000,
            ..Sample::default()
        }
    }

    fn phases(frames: Vec<PenFrame>) -> Vec<(Phase, Tool)> {
        frames
            .into_iter()
            .map(|frame| (frame.phase, frame.tool))
            .collect()
    }

    #[test]
    fn release_during_eraser_stroke_applies_at_hover() {
        use Phase::*;
        use Tool::*;
        let mut state = PenState::default();
        assert_eq!(phases(state.update(sample(false), true)), [(Hover, Eraser)]);
        assert_eq!(phases(state.update(sample(true), true)), [(Down, Eraser)]);
        assert_eq!(phases(state.update(sample(true), false)), [(Move, Eraser)]);
        assert_eq!(
            phases(state.update(sample(false), false)),
            [(Up, Eraser), (Leave, Eraser), (Hover, Pen),]
        );
        assert_eq!(phases(state.update(sample(true), false)), [(Down, Pen)]);
    }

    #[test]
    fn pressing_mid_stroke_does_not_split_it() {
        use Phase::*;
        use Tool::*;
        let mut state = PenState::default();
        assert_eq!(
            phases(state.update(sample(true), false)),
            [(Hover, Pen), (Down, Pen)]
        );
        assert_eq!(phases(state.update(sample(true), true)), [(Move, Pen)]);
        assert_eq!(
            phases(state.update(sample(false), true)),
            [(Up, Pen), (Leave, Pen), (Hover, Eraser),]
        );
    }

    #[test]
    fn sends_angle_changes_without_a_change_in_hover_position() {
        let mut state = PenState::default();
        let mut hover = sample(false);
        state.update(hover, false);
        hover.angles = Some(PenAngles {
            tilt_centidegrees: 0,
            orientation_centidegrees: 0,
        });
        assert_eq!(state.update(hover, false)[0].angles, hover.angles);
        hover.angles.as_mut().unwrap().tilt_centidegrees = 4500;
        assert_eq!(state.update(hover, false)[0].angles, hover.angles);
        assert!(state.update(hover, false).is_empty());
        assert_eq!(state.update(sample(false), false)[0].angles, None);
    }

    #[test]
    fn reset_releases_contact_and_forgets_tool() {
        let mut state = PenState::default();
        state.update(sample(true), true);
        let reset = state.reset();
        assert_eq!(
            phases(reset.clone()),
            [(Phase::Up, Tool::Eraser), (Phase::Leave, Tool::Eraser)]
        );
        assert!(reset.into_iter().all(|frame| frame.pressure == 0));
        assert!(state.reset().is_empty());
        assert_eq!(
            phases(state.update(sample(false), false)),
            [(Phase::Hover, Tool::Pen)]
        );
    }
}
