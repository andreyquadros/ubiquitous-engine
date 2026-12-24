//! Old copies of a row in space of the file that no row uses.
//!
//! `secure_delete` (see `db.rs`) makes SQLite overwrite the rows and the pages it frees.
//! SQLite before 3.55.0 misses one case. When rows move between neighbouring pages, a page
//! whose free space is in pieces is laid out again from its end (`rebuildPage` in its
//! `btree.c`), and the old bytes of the rows that moved stay where they were, between the
//! list of the page's rows and the first of them. No query returns those bytes and nothing
//! written to the row later reaches them, but they can be read in the file.
//!
//! It is rare: in models of what the app writes, one scrubbed block in a thousand at most.
//! What takes the bytes away is rebuilding the file (`VACUUM`), and that holds the database
//! for more than a second once the file has a few hundred megabytes. So the file is searched
//! first, which takes a seventh of that, and rebuilt only when there is something to clear.
//!
//! SQLite 3.55.0 overwrites that space itself. Once the bundled version is that one or a
//! newer one, there is nothing left to find and this module can go.

use rusqlite::{Connection, MAIN_DB};

use crate::error::StorageResult;
use crate::store::query_one;

const PAGE_SIZE: &str = "PRAGMA page_size";

/// Rebuilds the file from the rows it has when an old copy of the row whose first column is
/// the text `id` is left in space no row uses. In WAL mode the rebuilt pages are in the log
/// afterwards, and reach the file when it is folded.
pub(crate) fn clear_copies(conn: &Connection, id: &str) -> StorageResult<()> {
    if holds_copy(conn, id)? {
        conn.execute_batch("VACUUM")?;
        tracing::debug!("the file was rebuilt: it held an old copy of a row");
    }
    Ok(())
}

/// Whether a table page of the database has `id` in space no row uses. The first column is
/// enough to find every copy that still shows something of the row: rows written into that
/// space later take it from its end, so a copy loses its last columns first.
fn holds_copy(conn: &Connection, id: &str) -> StorageResult<bool> {
    let page_size: u32 = query_one(conn, PAGE_SIZE, [], |row| Ok(row.get(0)?))?;
    // The whole database, copied into memory for as long as the search takes. Reading the
    // file directly would not do: on Unix the locks SQLite holds on it belong to the
    // process, and closing a second handle to the file drops them all, with the command
    // line perhaps writing to the same file.
    let database = conn.serialize(MAIN_DB)?;
    Ok(database
        .chunks_exact(page_size as usize)
        .skip(1) // The first page has the schema.
        .filter_map(unused_space)
        .any(|space| (0..space.len()).any(|at| space[at..].starts_with(id.as_bytes()))))
}

/// What belongs to no row in a page of a table's rows: from the end of the list of where its
/// rows start to the first of them. `None` for every other kind of page.
///
/// The format: <https://www.sqlite.org/fileformat2.html#b_tree_pages>.
fn unused_space(page: &[u8]) -> Option<&[u8]> {
    const TABLE_ROWS: u8 = 13;
    const HEADER: usize = 8;
    let &[kind, _, _, rows_high, rows_low, first_high, first_low, _] =
        page.first_chunk::<HEADER>()?;
    if kind != TABLE_ROWS {
        return None;
    }
    let rows = usize::from(u16::from_be_bytes([rows_high, rows_low]));
    let first = usize::from(u16::from_be_bytes([first_high, first_low]));
    page.get(HEADER + 2 * rows..first)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A page of 64 bytes of the given kind with two rows, the first of them at byte 40.
    fn page(kind: u8) -> [u8; 64] {
        let mut page = [0; 64];
        page[..12].copy_from_slice(&[kind, 0, 0, 0, 2, 0, 40, 0, 0, 52, 0, 40]);
        page[40..].fill(b'r');
        page
    }

    #[test]
    fn the_space_between_the_list_of_rows_and_the_first_row_belongs_to_none() {
        let mut page = page(13);
        page[20..23].copy_from_slice(b"old");
        let space = unused_space(&page).unwrap();
        assert_eq!(space.len(), 40 - 12);
        assert!(space.windows(3).any(|bytes| bytes == b"old"));
        assert!(!space.contains(&b'r'), "no row is part of it");
    }

    #[test]
    fn a_page_of_another_kind_or_one_that_makes_no_sense_has_none() {
        // The inner pages of a table, both kinds of index page, and a page of a long text.
        for kind in [5, 2, 10, 0] {
            assert_eq!(unused_space(&page(kind)), None, "kind {kind}");
        }
        let mut broken = page(13);
        broken[3] = 0xff; // More rows than fit.
        assert_eq!(unused_space(&broken), None);
        let mut broken = page(13);
        broken[5] = 0xff; // The first row is past the end.
        assert_eq!(unused_space(&broken), None);
        assert_eq!(unused_space(&[13, 0, 0]), None);
        assert_eq!(unused_space(&[]), None);
    }
}
