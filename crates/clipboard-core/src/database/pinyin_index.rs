use crate::search::phonetic;
use rusqlite::{Connection, Result, functions::Context, functions::FunctionFlags};

const FLAGS: FunctionFlags = FunctionFlags::SQLITE_UTF8
    .union(FunctionFlags::SQLITE_DETERMINISTIC)
    .union(FunctionFlags::SQLITE_INNOCUOUS);

fn fields<'a>(ctx: &'a Context<'_>) -> impl Iterator<Item = &'a str> {
    (0..3).filter_map(|i| ctx.get_raw(i).as_str().ok())
}

pub(super) fn register_reader(conn: &Connection) -> Result<()> {
    conn.create_scalar_function("pinyin_matches", 4, FLAGS, |ctx| {
        let search = ctx.get_raw(3).as_str()?;
        Ok(phonetic::eligible(search)
            && fields(ctx)
                .any(|field| !field.is_ascii() && phonetic::ranges(field, search).next().is_some()))
    })
}

pub(super) fn install_writer(conn: &mut Connection) -> Result<()> {
    conn.create_scalar_function("pinyin_terms", 3, FLAGS, |ctx| {
        Ok(phonetic::index_terms(fields(ctx)))
    })?;
    // Only our writer has the Rust function. Persist invalidation, not the
    // function calls, so older clients and raw SQLite restores can still write.
    // An absent row is dirty; even a record without Chinese gets a docsize row.
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    tx.execute_batch(
        "CREATE VIRTUAL TABLE IF NOT EXISTS clipboard_pinyin USING fts5(
            pairs, content='', contentless_delete=1, detail=none, tokenize='ascii'
         );
         CREATE TRIGGER IF NOT EXISTS clipboard_pinyin_ad AFTER DELETE ON clipboard_items BEGIN
            DELETE FROM clipboard_pinyin WHERE rowid=old.id;
         END;
         CREATE TRIGGER IF NOT EXISTS clipboard_pinyin_bu
         BEFORE UPDATE OF text_content, file_paths, note ON clipboard_items BEGIN
            DELETE FROM clipboard_pinyin WHERE rowid=old.id;
         END;
         CREATE TEMP TRIGGER clipboard_pinyin_ai AFTER INSERT ON main.clipboard_items BEGIN
            INSERT INTO clipboard_pinyin(rowid, pairs)
            VALUES(new.id, pinyin_terms(new.text_content, new.file_paths, new.note));
         END;
         CREATE TEMP TRIGGER clipboard_pinyin_au
         AFTER UPDATE OF text_content, file_paths, note ON main.clipboard_items BEGIN
            INSERT INTO clipboard_pinyin(rowid, pairs)
            VALUES(new.id, pinyin_terms(new.text_content, new.file_paths, new.note));
         END;
         INSERT INTO clipboard_pinyin(rowid, pairs)
         SELECT id, pinyin_terms(text_content, file_paths, note) FROM clipboard_items
         WHERE id IN (SELECT id FROM clipboard_items EXCEPT SELECT rowid FROM clipboard_pinyin);",
    )?;
    tx.commit()
}
