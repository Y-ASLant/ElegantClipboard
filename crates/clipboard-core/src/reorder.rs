use crate::database::Database;
use anyhow::{Result, bail};
use rusqlite::params;

/// Move relative to a stable ID, including records outside the loaded/search window.
/// Return the new pin state only when the move crosses the pinned boundary.
pub fn move_item(
    db: &Database,
    from: i64,
    to: i64,
    after: bool,
    favorites: bool,
    group_id: Option<i64>,
) -> Result<Option<bool>> {
    let connection = db.write_connection();
    let mut connection = connection.lock();
    let tx = connection.transaction()?;
    let (pin_column, column) = if favorites {
        ("is_favorite_pinned", "favorite_order")
    } else {
        ("is_pinned", "sort_order")
    };
    let filter = if favorites { "AND is_favorite = 1" } else { "" };
    let group_filter = if group_id.is_some() {
        "group_id = ?1"
    } else {
        "group_id IS NULL"
    };
    let mut rows: Vec<(i64, bool)> = {
        let mut query = tx.prepare(&format!(
            "SELECT id, {pin_column} FROM clipboard_items
             WHERE {group_filter} AND content_type IN ('text', 'url', 'html', 'rtf', 'image', 'files') {filter}
             ORDER BY {pin_column} DESC, {column} DESC, sort_order DESC, created_at DESC, id DESC"
        ))?;
        query
            .query_map(rusqlite::params_from_iter(group_id), |row| {
                Ok((row.get(0)?, row.get(1)?))
            })?
            .collect::<Result<_, _>>()?
    };
    let Some(&(_, source_pinned)) = rows.iter().find(|(id, _)| *id == from) else {
        bail!("拖动的记录已不存在或已不属于当前视图");
    };
    let Some(&(_, target_pinned)) = rows.iter().find(|(id, _)| *id == to) else {
        bail!("目标记录已不存在或已不属于当前视图");
    };
    if from == to {
        return Ok(None);
    }
    let pin_change = (source_pinned != target_pinned).then_some(target_pinned);
    if let Some(pinned) = pin_change {
        tx.execute(
            &format!("UPDATE clipboard_items SET {pin_column} = ?1 WHERE id = ?2"),
            params![pinned, from],
        )?;
    }
    rows.retain(|(id, is_pinned)| *is_pinned == target_pinned && *id != from);
    let index = rows.iter().position(|(id, _)| *id == to).unwrap() + usize::from(after);
    rows.insert(index, (from, target_pinned));
    {
        let mut update = tx.prepare(&format!(
            "UPDATE clipboard_items SET {column} = ?1 WHERE id = ?2"
        ))?;
        for (index, (id, _)) in rows.iter().enumerate() {
            update.execute(params![(rows.len() - index) as i64, id])?;
        }
    }
    tx.commit()?;
    Ok(pin_change)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{History, PAGE_SIZE, database::GroupRepository};

    #[test]
    fn reorder_covers_unloaded_rows_and_rolls_back_failed_writes() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let history = History::open(dir.path().join("history.db"))?;
        for i in 0..105 {
            history.capture(&format!("record {i}"))?;
        }
        let all = history.list("", 200, false)?;
        let from = all[0].id;
        let to = all[104].id;
        history.reorder(from, to, true, false)?;
        let reordered = history.list("", 200, false)?;
        assert_eq!(reordered.last().unwrap().id, from);
        assert_eq!(reordered[0].id, all[1].id);
        let connection = history.db.write_connection();
        connection.lock().execute_batch(&format!(
            "CREATE TRIGGER reject_reorder BEFORE UPDATE OF sort_order ON clipboard_items
             WHEN OLD.id = {to} BEGIN SELECT RAISE(ABORT, 'test write failure'); END;"
        ))?;
        assert!(
            history
                .reorder(from, reordered[0].id, false, false)
                .is_err()
        );
        let actual: Vec<_> = history
            .list("", 200, false)?
            .iter()
            .map(|item| (item.id, item.sort_order))
            .collect();
        assert_eq!(
            actual,
            reordered
                .iter()
                .map(|item| (item.id, item.sort_order))
                .collect::<Vec<_>>()
        );
        Ok(())
    }

    #[test]
    fn insertion_persists_and_preserves_unloaded_and_filtered_neighbors() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("history.db");
        let history = History::open(path.clone())?;
        let a = history.capture("match a")?.unwrap();
        let b = history.capture("hidden b")?.unwrap();
        let c = history.capture("match c")?.unwrap();
        let d = history.capture("match d")?.unwrap();
        assert_eq!(history.reorder(a, d, false, false)?, None);
        let ids = |h: &History, favorites| -> Result<Vec<i64>> {
            Ok(h.list("", PAGE_SIZE, favorites)?
                .iter()
                .map(|item| item.id)
                .collect())
        };
        assert_eq!(ids(&history, false)?, vec![a, d, c, b]);
        history.reorder(a, b, true, false)?;
        assert_eq!(ids(&history, false)?, vec![d, c, b, a]);
        for id in [a, c, d] {
            history.toggle_favorite(id)?;
        }
        history.reorder(a, d, false, true)?;
        assert_eq!(ids(&history, true)?, vec![a, d, c]);
        assert_eq!(ids(&history, false)?, vec![d, c, b, a]);
        history.toggle_pin(d, false)?;
        history.reorder(a, d, false, false)?;
        assert_eq!(ids(&history, false)?, vec![a, d, c, b]);
        assert!(history.item(a)?.is_pinned);
        history.reorder(d, b, true, false)?;
        assert_eq!(ids(&history, false)?, vec![a, c, b, d]);
        assert!(!history.item(d)?.is_pinned);
        let before = ids(&history, false)?;
        assert!(history.reorder(a, -1, false, false).is_err());
        assert!(history.reorder(b, c, false, true).is_err());
        assert_eq!(ids(&history, false)?, before);
        drop(history);
        assert_eq!(ids(&History::open(path)?, false)?, before);
        Ok(())
    }

    #[test]
    fn cross_pin_reorder_is_atomic_and_uses_favorite_order() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let history = History::open(dir.path().join("history.db"))?;
        let first = history.capture("first")?.unwrap();
        let second = history.capture("second")?.unwrap();
        let pinned = history.capture("pinned")?.unwrap();
        history.toggle_pin(pinned, false)?;
        for id in [first, second, pinned] {
            history.toggle_favorite(id)?;
        }
        history.toggle_pin(pinned, true)?;

        assert_eq!(history.reorder(first, pinned, false, true)?, Some(true));
        let favorites = history.list("", PAGE_SIZE, true)?;
        assert_eq!(
            favorites.iter().map(|item| item.id).collect::<Vec<_>>(),
            vec![first, pinned, second]
        );
        let moved = history.item(first)?;
        assert!(moved.is_favorite_pinned);
        assert!(!moved.is_pinned);

        assert_eq!(history.reorder(pinned, second, true, true)?, Some(false));
        let moved = history.item(pinned)?;
        assert!(!moved.is_favorite_pinned);
        assert!(moved.is_pinned);
        let before = history.list("", PAGE_SIZE, false)?;
        history
            .db
            .write_connection()
            .lock()
            .execute_batch(&format!(
                "CREATE TRIGGER reject_cross_pin BEFORE UPDATE OF sort_order ON clipboard_items
             WHEN OLD.id = {pinned} BEGIN SELECT RAISE(ABORT, 'test write failure'); END;"
            ))?;
        assert!(history.reorder(first, pinned, false, false).is_err());
        assert!(!history.item(first)?.is_pinned);
        assert!(history.item(first)?.is_favorite_pinned);
        assert_eq!(
            history
                .list("", PAGE_SIZE, false)?
                .iter()
                .map(|item| (item.id, item.is_pinned, item.sort_order))
                .collect::<Vec<_>>(),
            before
                .iter()
                .map(|item| (item.id, item.is_pinned, item.sort_order))
                .collect::<Vec<_>>()
        );
        Ok(())
    }

    #[test]
    fn custom_group_reorder_cannot_cross_group_boundary() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let history = History::open(dir.path().join("history.db"))?;
        let default_item = history.capture("default")?.unwrap();
        let first = history.capture("group first")?.unwrap();
        let second = history.capture("group second")?.unwrap();
        let groups = GroupRepository::new(&history.db);
        let group = groups.create("常用")?;
        groups.move_item_to_group(first, Some(group.id))?;
        groups.move_item_to_group(second, Some(group.id))?;

        history.reorder_in_group(first, second, false, false, Some(group.id))?;
        let in_group = history.list_in_group("", PAGE_SIZE, false, Some(group.id))?;
        assert_eq!(
            in_group.iter().map(|item| item.id).collect::<Vec<_>>(),
            vec![first, second]
        );
        assert_eq!(history.list("", PAGE_SIZE, false)?[0].id, default_item);
        assert!(
            history
                .reorder_in_group(first, default_item, false, false, Some(group.id))
                .is_err()
        );
        assert!(history.reorder(first, default_item, false, false).is_err());
        Ok(())
    }
}
