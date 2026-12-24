//! From the switch to a track's start line, unseen: buttons tapped through the menus, and the track put where the menus keep theirs.
//!
//! The game's own code does everything as if somebody had chosen the track; only a few of the menu's bytes are written from here, while
//! the game stands still. So it works for tracks that aren't open in the player's game.

use std::path::Path;
use std::sync::Arc;

use n64mem::Mem;
use runtime::{Machine, Pad};
use serde_json::Value;

/// Where the pool of the menus (`"Hang"`) and of the race's judge (`"Jdge"`) have the address of their one record.
const MENU: u32 = 0x800A_2068;
const JUDGE: u32 = 0x800A_2090;
/// The pool of the pods (`"Test"`).
const PODS: u32 = 0x800A_1FF0;

const A: u16 = 0x8000;
/// Tracks there are in the game's table.
const TRACKS: usize = 25;
/// A minute and a half of the console's: more than twice what the way takes.
const LONGEST: u64 = 5400;

/// What the race is at (`[judge + 8] & 0xF`, `func_8005337C`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    None,
    /// The view goes round the track, or along the grid.
    Shown(u32),
    /// So many seconds until it starts.
    Before(f32),
    /// For so many seconds.
    Racing(f32),
    Over,
}

fn record(m: &Mem, at: u32) -> Option<u32> {
    Some(m.read_u32(at)).filter(|a| (0x8000_0000..0x8080_0000).contains(a))
}

pub fn state(machine: &Arc<Machine>) -> State {
    machine.look(|r, _| state_in(&r.mem()))
}

fn state_in(m: &Mem) -> State {
    let Some(judge) = record(m, JUDGE) else { return State::None };
    if record(m, PODS).is_none() || m.read_u32(judge + 0x10) == 0 {
        return State::None;
    }
    let time = m.read_f32(judge + 0xC);
    match m.read_u32(judge + 8) & 0xF {
        // (Before the first step of a race nothing is set yet.)
        0 if time > 0.0 => State::Before(time),
        0 => State::None,
        1 => State::Racing(time),
        2 => State::Over,
        s => State::Shown(s),
    }
}

/// The number of the track meant by `name`: the number itself, or a part of the name it has in `tracks.json`.
pub fn track(assets: &Path, custom: &Path, name: &str) -> Result<usize, String> {
    if let Ok(n) = name.parse::<usize>() {
        return if n < TRACKS { Ok(n) } else { Err(format!("there are {TRACKS} tracks, 0 to {}", TRACKS - 1)) };
    }
    let names = names(assets, custom)?;
    let found: Vec<usize> = (0..names.len()).filter(|&k| names[k].to_lowercase().contains(&name.to_lowercase())).collect();
    match found[..] {
        [one] => Ok(one),
        _ => Err(format!(
            "{} of the tracks have \"{name}\" in their name:\n{}",
            if found.is_empty() { "none".into() } else { found.len().to_string() },
            names.iter().enumerate().map(|(k, n)| format!("{k:3}  {n}\n")).collect::<String>()
        )),
    }
}

/// The tracks' names, one of one's own before the original's.
pub fn names(assets: &Path, custom: &Path) -> Result<Vec<String>, String> {
    let file = [custom, assets].map(|d| d.join("tracks.json")).into_iter().find(|f| f.is_file()).ok_or("there is no tracks.json: start racer once, it makes the folder assets")?;
    let text = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    let list: Value = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))?;
    Ok(list.as_array().into_iter().flatten().map(|t| t["name"].as_str().unwrap_or("?").trim_start_matches('~').to_string()).collect())
}

/// Runs a machine just switched on until the countdown of a free race on `track` begins: 12 racers, 3 laps.
pub fn to_the_line(machine: &Arc<Machine>, track: usize) -> Result<(), String> {
    for picture in 0..LONGEST {
        let there = machine.look(|r, d| {
            let mut m = r.mem();
            let state = state_in(&m);
            if let (State::None, Some(menu)) = (state, record(&m, MENU)) {
                // `func_8004F358` takes the track from here; no tournament, not against the clock, one player, 3 laps, not mirrored.
                m.write_u8(menu + 0x5D, track as u8);
                for (at, v) in [(0x6C, 0), (0x6D, 0), (0x6E, 0), (0x70, 1), (0x71, 12), (0x8E, 3)] {
                    m.write_u8(menu + at, v);
                }
            }
            let there = matches!(state, State::Before(_));
            // (A tap: held for a few pictures, then let go for as long, since the game only looks now and then.)
            let buttons = if !there && picture % 16 < 6 { A } else { 0 };
            d.pif.pads[0] = Some(Pad { buttons, ..Pad::default() });
            there
        });
        if there {
            return Ok(());
        }
        machine.run(1)?;
    }
    Err(format!("the game didn't come to the start line of track {track} in {} s", LONGEST / 60))
}
