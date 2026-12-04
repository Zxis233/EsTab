use estab_protocol::{PRIMARY, PenState, Sample};
use std::{io, thread, time::Duration};

use crate::windows::{self, PenDevice};

pub const INTERVAL: Duration = Duration::from_millis(10);

pub fn strokes(eraser: u8) -> Vec<Sample> {
    let mut trace = Vec::new();
    trace.push(sample(8_000, 25_000, false, 0, 0));
    for step in 0..=40 {
        trace.push(sample(
            8_000 + step * 1_200,
            25_000,
            true,
            0,
            4_000 + step * 1_400,
        ));
    }
    trace.push(sample(56_000, 25_000, false, 0, 0));

    trace.push(sample(32_000, 15_000, false, eraser, 0));
    for step in 0..=25 {
        let buttons = if step < 8 { eraser } else { 0 };
        trace.push(sample(32_000, 15_000 + step * 800, true, buttons, 36_000));
    }
    trace.push(sample(32_000, 35_000, false, 0, 0));

    trace.push(sample(12_000, 48_000, false, 0, 0));
    for step in 0..=30 {
        trace.push(sample(
            12_000 + step * 1_400,
            48_000,
            true,
            0,
            5_000 + step * 1_600,
        ));
    }
    trace.push(sample(54_000, 48_000, false, 0, 0));
    trace
}

pub fn sample(x: u16, y: u16, contact: bool, buttons: u8, pressure: u16) -> Sample {
    Sample {
        x,
        y,
        in_range: true,
        contact,
        buttons,
        pressure,
        time_ms: 0,
        angles: None,
    }
}

pub fn paint() -> io::Result<()> {
    let (window, map) = windows::wait_for_paint_canvas()?;
    let mut state = PenState::default();
    let pen = PenDevice::new()?;
    let result = (|| {
        for sample in strokes(PRIMARY) {
            for frame in state.update(sample, sample.buttons & PRIMARY != 0) {
                let point = map.point(frame.x, frame.y);
                if windows::foreground() != window || !windows::belongs_to(window, point) {
                    return Err(io::Error::other("画图失去焦点，已结束演示"));
                }
                pen.send(frame, point)?;
            }
            thread::sleep(INTERVAL);
        }
        for frame in state.reset() {
            pen.send(frame, map.point(frame.x, frame.y))?;
        }
        Ok(())
    })();
    drop(pen);
    result?;
    println!("Windows 已接收演示输入。请在画布确认上方笔画被擦除一段，下方笔画恢复书写。");
    Ok(())
}
