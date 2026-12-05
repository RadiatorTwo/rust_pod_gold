//! Saving a championship. The statistics screen after a championship race (menu 60) has a Save
//! button (item 9, it leads to the 16 slots of menu 45, then the name, 0x434a58 writes
//! Data\ChShip\PODn.NS). The original lets it be pressed only after every fourth race (race
//! index [0x6681ac] 3, 7, 11; 0x434120): after the others it stays dark and does nothing, and
//! quitting loses the races since (issue #5). With "Save every race" (F10, Gameplay) it can be
//! pressed after every race but the last, under the original's other conditions.

use recomp::rt::{Cpu, call_original};
use recomp::ver::Us;
use win32::platform::mem;
use win32::platform::setting::Setting;

pub static SAVE_EVERY_RACE: Setting = Setting::new("SaveEveryRace", "SAVE_EVERY_RACE", true);

/// The statistics menu's event function (ecx: the event; 0x434061.. sets the buttons' states).
pub const STATS_EVENT: Us = Us(0x43404a);
const STATS_MENU: u32 = 60;
const SAVE_ITEM: u32 = 9;

const CURRENT_MENU: Us = Us(0x4fcb44);
const MENUS: Us = Us(0x4fca1c);
/// A menu's items (pointers) start at +0x54; an item's state at +0x70 (1: can be pressed,
/// 0: dark, -1: not shown).
const MENU_ITEMS: u32 = 0x54;
const ITEM_STATE: u32 = 0x70;

const RACE_INDEX: Us = Us(0x6681ac);
const RACE_COUNT: Us = Us(0x6681a8);
const MODE_FLAGS: Us = Us(0x668184);
const MODE_FLAGS_2: Us = Us(0x668189);
/// Saving allowed at all (0x4342d4 checks it too).
const SAVE_ALLOWED: Us = Us(0x4ee110);

pub fn stats_event(c: &mut Cpu) {
    call_original(c, STATS_EVENT.at());
    if !SAVE_EVERY_RACE.get() {
        return;
    }
    let m = mem();
    if m.rd32(CURRENT_MENU.at()) != STATS_MENU {
        return;
    }
    let menu = m.rd32(MENUS.at() + STATS_MENU * 4);
    if menu == 0 {
        return;
    }
    let item = m.rd32(menu + MENU_ITEMS + SAVE_ITEM * 4);
    if item == 0 || m.rd32(item + ITEM_STATE) != 0 {
        return;
    }
    // the original's conditions (0x434120..0x4342f0) without the every fourth race
    let race = m.rd32(RACE_INDEX.at()) as i32;
    let last = m.rd32(RACE_COUNT.at()) as i32 - 1;
    let ok = (0..last).contains(&race)
        && m.rd8(MODE_FLAGS.at()) & 7 == 0
        && m.rd8(MODE_FLAGS_2.at()) & 0x18 == 0
        && m.rd32(SAVE_ALLOWED.at()) != 0;
    if ok {
        m.wr32(item + ITEM_STATE, 1);
    }
}
