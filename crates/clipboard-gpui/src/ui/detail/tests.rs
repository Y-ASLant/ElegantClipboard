use super::{Cursor, Page, Session};

#[test]
fn quick_navigation_and_scope_reset_reject_even_a_return_to_the_same_record() {
    let mut cursor = Cursor::default();
    let (_, a) = cursor.follow(Some(11)).unwrap();
    let (_, b) = cursor.follow(Some(22)).unwrap();
    let (_, c) = cursor.follow(Some(33)).unwrap();
    assert!(!cursor.accepts(11, a));
    assert!(!cursor.accepts(22, b));
    assert!(cursor.accepts(33, c));
    cursor.follow(None);
    assert!(!cursor.accepts(33, c));
    let (_, reopened) = cursor.follow(Some(11)).unwrap();
    assert!(!cursor.accepts(11, a));
    assert!(cursor.accepts(11, reopened));
}

#[test]
fn fixed_record_survives_filter_and_refreshes_without_switching_to_another_row() {
    let mut session = Session::default();
    let (_, before) = session.cursor.follow(Some(11)).unwrap();
    session.cursor.locked = true;
    assert_eq!(session.cursor.follow(None), None);
    assert_eq!(session.cursor.follow(Some(22)), None);
    session.invalidate();
    let (id, updated) = session.cursor.follow(Some(22)).unwrap();
    assert_eq!(id, 11);
    assert!(!session.cursor.accepts(id, before));
    assert!(session.cursor.accepts(id, updated));
    session.cursor.locked = false;
    assert_eq!(session.cursor.follow(Some(22)).unwrap().0, 22);
}

#[test]
fn deleted_or_closed_preview_cannot_be_restored_by_an_in_flight_reply() {
    let mut session = Session::default();
    let (_, pending) = session.cursor.follow(Some(11)).unwrap();
    session.cursor.locked = true;
    session.deleted(22);
    assert!(session.cursor.accepts(11, pending));
    session.deleted(11);
    assert!(matches!(session.page, Page::Missing));
    assert!(!session.cursor.accepts(11, pending));
    assert_eq!(session.cursor.follow(Some(22)), None);
    session.reset();
    let (_, new_request) = session.cursor.follow(Some(11)).unwrap();
    assert!(!session.locked());
    session.reset();
    session.cursor.follow(Some(11));
    assert!(!session.cursor.accepts(11, new_request));
}
