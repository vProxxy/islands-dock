//! File search for the launcher, using the Windows Search index (the same index Start-menu
//! search uses). Queries go to the index's OLE DB provider ("Search.CollatorDSO") in-process,
//! on one long-lived worker thread that keeps its connection open between searches.
#![allow(unsafe_op_in_unsafe_fn)]

use serde::Serialize;
use std::mem::{offset_of, size_of};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Mutex, OnceLock};
use windows::core::{Interface, GUID, HSTRING};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
use windows::Win32::System::Search::{
    IAccessor, ICommandText, IDBCreateCommand, IDBCreateSession, IDBInitialize, IDataInitialize, IRowset, DBACCESSOR_ROWDATA,
    DBBINDING, DBMEMOWNER_CLIENTOWNED, DBPARAMIO_NOTPARAM, DBPART_LENGTH, DBPART_STATUS, DBPART_VALUE, DBSTATUS_S_OK,
    DBTYPE_WSTR, HACCESSOR, MSDAINITIALIZE,
};

/// The "default" SQL dialect GUID (not exported by the windows crate).
const DBGUID_DEFAULT: GUID = GUID::from_u128(0xc8b521fb_5cf3_11ce_ade5_00aa0044773d);
const CONNECTION: &str = "Provider=Search.CollatorDSO;Extended Properties='Application=Windows';";
/// How many rows we ask the index for; we re-rank and keep the best few.
const FETCH: usize = 24;

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct FileHit {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
}

// ---------- the query text ----------

/// Makes user text safe inside a quoted `LIKE '...'` pattern: quotes doubled, and the
/// LIKE wildcards (% _ [) wrapped in brackets so they match literally.
fn like_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '\'' => out.push_str("''"),
            '%' => out.push_str("[%]"),
            '_' => out.push_str("[_]"),
            '[' => out.push_str("[[]"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// SQL for the index: every word must appear in the file name, newest first, inside the
/// user's own folder (skipping AppData, dot-folders like .cargo, and node_modules, which are
/// full of app and tool internals).
fn build_sql(query: &str, home: &str) -> Option<String> {
    let words: Vec<String> = query
        .split_whitespace()
        .take(6)
        .map(|w| w.chars().take(64).collect::<String>())
        .map(|w| like_escape(&w))
        .filter(|w| !w.is_empty())
        .collect();
    if words.is_empty() {
        return None;
    }
    let scope = home.replace('\\', "/").replace('\'', "''");
    let appdata = format!("{}\\AppData\\%", home.replace('\'', "''").replace('%', "[%]").replace('_', "[_]").replace('[', "[[]"));
    let mut sql = format!(
        "SELECT TOP {FETCH} System.ItemPathDisplay, System.ItemNameDisplay FROM SystemIndex \
         WHERE SCOPE='file:{scope}' AND System.ItemPathDisplay NOT LIKE '{appdata}' \
         AND System.ItemPathDisplay NOT LIKE '%\\.%' AND System.ItemPathDisplay NOT LIKE '%\\node[_]modules\\%' \
         AND System.FileExtension <> '.lnk' AND System.FileExtension <> '.url'"
    );
    for w in &words {
        sql.push_str(&format!(" AND System.ItemNameDisplay LIKE '%{w}%'"));
    }
    sql.push_str(" ORDER BY System.DateModified DESC");
    Some(sql)
}

/// Names that start with the query come first; otherwise keep the index's newest-first order.
fn rank(mut hits: Vec<FileHit>, query: &str, limit: usize) -> Vec<FileHit> {
    let q = query.trim().to_lowercase();
    hits.sort_by_key(|h| !h.name.to_lowercase().starts_with(&q));
    hits.truncate(limit);
    hits
}

// ---------- OLE DB ----------

const PATH_CHARS: usize = 1024;
const NAME_CHARS: usize = 512;

#[repr(C)]
struct Row {
    path_status: u32,
    path_len: usize,
    path: [u16; PATH_CHARS],
    name_status: u32,
    name_len: usize,
    name: [u16; NAME_CHARS],
}

fn binding(ordinal: usize, value: usize, len: usize, status: usize, chars: usize) -> DBBINDING {
    DBBINDING {
        iOrdinal: ordinal,
        obValue: value,
        obLength: len,
        obStatus: status,
        dwPart: (DBPART_VALUE.0 | DBPART_LENGTH.0 | DBPART_STATUS.0) as u32,
        dwMemOwner: DBMEMOWNER_CLIENTOWNED.0 as u32,
        eParamIO: DBPARAMIO_NOTPARAM.0 as u32,
        cbMaxLen: chars * 2,
        wType: DBTYPE_WSTR.0 as u16,
        ..Default::default()
    }
}

fn wide(buf: &[u16], len_bytes: usize) -> String {
    let n = (len_bytes / 2).min(buf.len());
    String::from_utf16_lossy(&buf[..n])
}

/// An open connection to the index.
struct Index {
    create: IDBCreateCommand,
}

impl Index {
    unsafe fn open() -> windows::core::Result<Index> {
        let init: IDataInitialize = CoCreateInstance(&MSDAINITIALIZE, None, CLSCTX_INPROC_SERVER)?;
        let mut source: Option<windows::core::IUnknown> = None;
        init.GetDataSource(None, CLSCTX_INPROC_SERVER.0, &HSTRING::from(CONNECTION), &IDBInitialize::IID, &mut source)?;
        let source: IDBInitialize = source.ok_or(windows::core::Error::from_hresult(windows::Win32::Foundation::E_FAIL))?.cast()?;
        source.Initialize()?;
        let session = source.cast::<IDBCreateSession>()?.CreateSession(None, &IDBCreateCommand::IID)?;
        Ok(Index { create: session.cast()? })
    }

    unsafe fn run(&self, sql: &str) -> windows::core::Result<Vec<FileHit>> {
        let cmd: ICommandText = self.create.CreateCommand(None, &ICommandText::IID)?.cast()?;
        cmd.SetCommandText(&DBGUID_DEFAULT, &HSTRING::from(sql))?;
        let mut rows: Option<windows::core::IUnknown> = None;
        cmd.Execute(None, &IRowset::IID, None, None, Some(&mut rows))?;
        let Some(rows) = rows else { return Ok(Vec::new()) };
        let rowset: IRowset = rows.cast()?;
        let accessor: IAccessor = rowset.cast()?;

        let bindings = [
            binding(1, offset_of!(Row, path), offset_of!(Row, path_len), offset_of!(Row, path_status), PATH_CHARS),
            binding(2, offset_of!(Row, name), offset_of!(Row, name_len), offset_of!(Row, name_status), NAME_CHARS),
        ];
        let mut hacc = HACCESSOR::default();
        accessor.CreateAccessor(DBACCESSOR_ROWDATA.0 as u32, bindings.len(), bindings.as_ptr(), size_of::<Row>(), &mut hacc, None)?;

        let mut out = Vec::new();
        let mut row: Box<Row> = Box::new(std::mem::zeroed());
        let mut handles = [0usize; FETCH];
        let result = (|| -> windows::core::Result<()> {
            loop {
                let mut got = 0usize;
                let mut ptr = handles.as_mut_ptr();
                // Called through the vtable: the generated wrapper for GetNextRows takes the
                // row-handle array in a shape that doesn't match how the provider fills it.
                (Interface::vtable(&rowset).GetNextRows)(rowset.as_raw(), 0, 0, FETCH as isize, &mut got, &mut ptr).ok()?;
                if got == 0 {
                    break;
                }
                for &h in &handles[..got] {
                    if rowset.GetData(h, hacc, &mut *row as *mut Row as *mut _).is_ok()
                        && row.path_status == DBSTATUS_S_OK.0 as u32
                        && row.name_status == DBSTATUS_S_OK.0 as u32
                    {
                        let path = wide(&row.path, row.path_len);
                        let name = wide(&row.name, row.name_len);
                        let is_dir = std::path::Path::new(&path).is_dir();
                        out.push(FileHit { name, path, is_dir });
                    }
                }
                let _ = rowset.ReleaseRows(got, handles.as_ptr(), std::ptr::null(), std::ptr::null_mut(), std::ptr::null_mut());
                if out.len() >= FETCH {
                    break;
                }
            }
            Ok(())
        })();
        let _ = accessor.ReleaseAccessor(hacc, None);
        result.map(|_| out)
    }
}

// ---------- the worker thread ----------

type Job = (String, usize, Sender<Vec<FileHit>>);

fn worker() -> &'static Mutex<Sender<Job>> {
    static TX: OnceLock<Mutex<Sender<Job>>> = OnceLock::new();
    TX.get_or_init(|| {
        let (tx, rx) = channel::<Job>();
        std::thread::Builder::new()
            .name("file-search".into())
            .spawn(move || serve(rx))
            .expect("file search thread");
        Mutex::new(tx)
    })
}

fn serve(rx: Receiver<Job>) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let home = std::env::var("USERPROFILE").unwrap_or_default();
    let mut index: Option<Index> = None;
    while let Ok(mut job) = rx.recv() {
        // Only the newest search matters; answer older queued ones with nothing.
        while let Ok(newer) = rx.try_recv() {
            let _ = job.2.send(Vec::new());
            job = newer;
        }
        let (query, limit, reply) = job;
        let hits = match build_sql(&query, &home) {
            // An empty search just opens the connection, so the first real one is quick.
            None => {
                if index.is_none() {
                    index = unsafe { Index::open() }.ok();
                }
                Vec::new()
            }
            Some(sql) => {
                if index.is_none() {
                    index = unsafe { Index::open() }.ok();
                }
                match index.as_ref().map(|i| unsafe { i.run(&sql) }) {
                    Some(Ok(h)) => rank(h, &query, limit),
                    Some(Err(_)) => {
                        // The connection may have gone stale (e.g. the search service restarted): retry once.
                        index = unsafe { Index::open() }.ok();
                        index
                            .as_ref()
                            .and_then(|i| unsafe { i.run(&sql) }.ok())
                            .map(|h| rank(h, &query, limit))
                            .unwrap_or_default()
                    }
                    None => Vec::new(),
                }
            }
        };
        let _ = reply.send(hits);
    }
}

/// Blocking search; used by the command and by the test below.
pub fn search(query: &str, limit: usize) -> Vec<FileHit> {
    let (tx, rx) = channel();
    if worker().lock().map(|w| w.send((query.to_string(), limit, tx))).is_err() {
        return Vec::new();
    }
    rx.recv().unwrap_or_default()
}

/// Files and folders in the user's folder whose names contain every word of `query`.
#[tauri::command]
pub async fn search_files(query: String, limit: Option<usize>) -> Vec<FileHit> {
    let limit = limit.unwrap_or(8).clamp(1, 20);
    tauri::async_runtime::spawn_blocking(move || search(&query, limit))
        .await
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_quotes_and_wildcards() {
        assert_eq!(like_escape("it's 50%_[x]"), "it''s 50[%][_][[]x]");
        let sql = build_sql("o'brien  notes", "C:\\Users\\A B").unwrap();
        assert!(sql.contains("LIKE '%o''brien%'"));
        assert!(sql.contains("LIKE '%notes%'"));
        assert!(sql.contains("SCOPE='file:C:/Users/A B'"));
        assert!(build_sql("   ", "C:\\Users\\x").is_none());
    }

    #[test]
    fn prefix_matches_first() {
        let h = |n: &str| FileHit { name: n.into(), path: n.into(), is_dir: false };
        let r = rank(vec![h("my readme"), h("Readme.md"), h("old readme")], "readme", 2);
        assert_eq!(r[0].name, "Readme.md");
        assert_eq!(r.len(), 2);
    }

    /// Read-only check against this PC's real index:
    /// `cargo test --lib filesearch -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_index_query() {
        let t = std::time::Instant::now();
        search("", 8);
        println!("warm-up (open the index): {:?}", t.elapsed());
        for q in ["readme", "o'brien", "50%"] {
            let t = std::time::Instant::now();
            let hits = search(q, 8);
            println!("{q:?}: {} hits in {:?}", hits.len(), t.elapsed());
            for h in &hits {
                println!("  {}{}  ->  {}", h.name, if h.is_dir { " (folder)" } else { "" }, h.path);
            }
        }
        let t = std::time::Instant::now();
        let hits = search("readme", 8);
        println!("second 'readme' search: {} hits in {:?}", hits.len(), t.elapsed());
        assert!(!hits.is_empty(), "expected at least one 'readme' file in the index");
    }
}
