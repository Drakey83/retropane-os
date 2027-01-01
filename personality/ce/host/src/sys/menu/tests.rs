use std::cell::RefCell;
use std::rc::Rc;
use std::vec::Vec;

use super::super::desk::Input;
use super::super::pretend::Pretend;
use super::*;

fn add(p: &Pretend, m: u32, how: u32, id: u32, s: &str) {
    assert_eq!(p.core("AppendMenuW", &[m, how, id, p.wide(s)]), 1);
}

/// File (New, Open, a line, More (Deep)), Help.
fn some(p: &Pretend) -> [u32; 3] {
    let deep = p.core("CreatePopupMenu", &[]);
    add(p, deep, 0, 30, "Deep");
    let file = p.core("CreatePopupMenu", &[]);
    add(p, file, 0, 10, "New");
    add(p, file, MF_GRAYED, 11, "Open");
    add(p, file, MF_SEPARATOR, 0, "");
    add(p, file, MF_POPUP, deep, "More");
    let top = p.core("CreateMenu", &[]);
    add(p, top, MF_POPUP, file, "File");
    add(p, top, 0, 20, "Help");
    [top, file, deep]
}

#[test]
fn a_menu_is_made_asked_and_changed() {
    let p = Pretend::new();
    let [top, file, deep] = some(&p);
    assert_eq!(p.core("GetSubMenu", &[top, 0]), file);
    assert_eq!(p.core("GetSubMenu", &[file, 3]), deep);
    assert_eq!(p.core("GetSubMenu", &[top, 1]), 0);
    // by what it says, in the menus it opens too; how it was
    assert_eq!(p.core("EnableMenuItem", &[top, 11, 0]), MF_GRAYED);
    assert_eq!(p.core("EnableMenuItem", &[top, 11, 1]), 0);
    assert_eq!(p.core("CheckMenuItem", &[top, 30, 8]), 0);
    assert_eq!(p.core("CheckMenuItem", &[deep, 0, 0x400]), 8);
    assert_eq!(p.core("CheckMenuItem", &[top, 99, 8]), u32::MAX);
    // one more before another, and one gone
    let s = p.wide("Save");
    assert_eq!(p.core("InsertMenuW", &[top, 11, 0, 12, s]), 1);
    let at = p.room(44);
    let to = p.room(20);
    p.write_words(at, &[44, 0x12, 0, 0, 0, 0, 0, 0, 0, to, 10]);
    assert_eq!(p.core("GetMenuItemInfoW", &[file, 1, 1, at]), 1);
    assert_eq!((p.word(at + 16), p.word(at + 40)), (12, 4));
    assert_eq!(Cx::new(&p, 0).wide(to).len(), 4);
    assert_eq!(p.core("DeleteMenu", &[top, 12, 0]), 1);
    assert_eq!(p.core("DeleteMenu", &[top, 12, 0]), 0);
    // a menu takes those it opens with it
    assert_eq!(p.core("DestroyMenu", &[top]), 1);
    assert_eq!(p.core("DestroyMenu", &[deep]), 0);
    assert_eq!(p.core("AppendMenuW", &[top, 0, 1, s]), 0);
}

#[test]
fn a_menu_in_itself_is_looked_in_once() {
    let p = Pretend::new();
    let m = p.core("CreateMenu", &[]);
    add(&p, m, MF_POPUP, m, "Round");
    assert_eq!(p.core("CheckMenuItem", &[m, 5, 8]), u32::MAX);
    assert_eq!(p.core("DestroyMenu", &[m]), 1);
}

/// What a program is told while `f` runs in it.
fn told(f: impl FnOnce(&Pretend, u32) -> u32) -> (u32, Vec<(u32, u32)>) {
    let log = Rc::new(RefCell::new(Vec::new()));
    let l = log.clone();
    let mut p = Pretend::new();
    p.script = Box::new(move |p, _, [h, m, w, x]| {
        l.borrow_mut().push((m, w));
        p.core("DefWindowProcW", &[h, m, w, x])
    });
    let name = p.wide("Pool");
    let wc: Vec<u8> = [0, 0x5000, 0, 0, 1, 0, 0, 0, 0, name]
        .iter()
        .flat_map(|w: &u32| w.to_le_bytes())
        .collect();
    p.core("RegisterClassW", &[p.put(&wc)]);
    let a = [0, name, 0, 0x1000_0000, 0, 0, 240, 320, 0, 0, 1, 0];
    let h = p.core("CreateWindowExW", &a);
    let got = f(&p, h);
    let m = p.room(28);
    while p.core("PeekMessageW", &[m, 0, 0, 0, 1]) != 0 {
        p.core("DispatchMessageW", &[m]);
    }
    let all = log.borrow().clone();
    (got, all)
}

#[test]
fn a_list_opens_and_the_pad_or_the_stylus_chooses() {
    // down, down: past the grey one and the line; into the next; its first
    let keys = |k: &[u8]| {
        k.iter()
            .flat_map(|&k| [Input::Key(k, true), Input::Key(k, false)])
            .collect::<Vec<_>>()
    };
    let (_, all) = told(|p, h| {
        let [_, file, _] = some(p);
        p.input
            .borrow_mut()
            .extend(keys(&[0x28, 0x28, 0x27, 0x28, 0x0D]));
        p.core("TrackPopupMenuEx", &[file, 0, 20, 20, h, 0])
    });
    assert!(all.contains(&(WM_COMMAND, 30)), "{all:?}");
    // only said, by the stylus on its first line
    let (got, all) = told(|p, h| {
        let [_, file, _] = some(p);
        p.input.borrow_mut().extend([Input::Pen(50, 26), Input::Up]);
        p.core("TrackPopupMenuEx", &[file, 0x100, 20, 20, h, 0])
    });
    assert_eq!(got, 10);
    assert!(!all.iter().any(|m| m.0 == WM_COMMAND));
    // beside it: nothing
    let (got, _) = told(|p, h| {
        let [_, file, _] = some(p);
        p.input
            .borrow_mut()
            .extend([Input::Pen(230, 310), Input::Up]);
        p.core("TrackPopupMenuEx", &[file, 0x100, 20, 20, h, 0])
    });
    assert_eq!(got, 0);
}
