//! Separate local long-form shelf. One strict SQLite transaction stores the
//! exact original BLOB and bounded source metadata; no authoring DB or delete.
use crate::{canonical_local_disk_dir,inspect_opened_file_handle,is_reparse_metadata,longform_epub,longform_preview,normalized_path_key,path_strictly_inside_root,strip_windows_verbatim};
use rusqlite::{Connection,OpenFlags,OptionalExtension,TransactionBehavior,params};
use serde::Serialize;
use std::{fs::{self,File,OpenOptions},path::{Path,PathBuf},sync::{Arc,Mutex}};
const MAX_BOOKS:usize=32;
const MAX_BYTES:u64=512*1024*1024;
const MAX_DB_BYTES:u64=600*1024*1024;
const MAX_METADATA:usize=128*1024;
const ROOT_NAME:&str="longform-library";
const DB_NAME:&str="editions.sqlite";
const APP_ID:i64=0x504d4c46;
const SCHEMA:&str="CREATE TABLE editions(sha256 TEXT PRIMARY KEY CHECK(length(sha256)=64),bytes INTEGER NOT NULL CHECK(bytes BETWEEN 1 AND 75497472),metadata TEXT NOT NULL CHECK(length(CAST(metadata AS BLOB)) BETWEEN 1 AND 131072),original BLOB NOT NULL CHECK(length(original)=bytes)) STRICT, WITHOUT ROWID";
type Result<T>=std::result::Result<T,String>;
#[derive(Debug,Serialize)]
pub struct ShelfListing {pub books:Vec<longform_epub::CatalogMetadata>,pub used_bytes:u64,pub pending_count:usize,pub max_bytes:u64,pub max_books:usize}
#[derive(Debug,Serialize)]
pub struct AddResult {pub sha256:String,pub duplicate:bool}
#[derive(Clone)]
pub struct ShelfStore {profile:PathBuf, serial:Arc<Mutex<()>>}
fn valid_id(id:&str)->bool {id.len()==64&&id.bytes().all(|b|b.is_ascii_digit()||matches!(b,b'a'..=b'f'))}
fn same_path(a:&Path,b:&Path)->bool{matches!((normalized_path_key(a),normalized_path_key(b)),(Some(a),Some(b)) if a==b)}
fn decode_metadata(json:&str,id:&str,n:i64)->Result<longform_epub::CatalogMetadata>{
 if json.len()>MAX_METADATA||!valid_id(id)||n<1||n>longform_epub::ARCHIVE_MAX as i64{return Err("Invalid stored shelf metadata identity or size".into())}
 let meta:longform_epub::CatalogMetadata=serde_json::from_str(json).map_err(|_|"Invalid shelf metadata")?;
 meta.validate()?;
 if meta.sha256!=id||meta.bytes!=n as usize{return Err("Stored shelf metadata identity mismatch".into())}
 Ok(meta)
}
struct PinnedDb {conn:Connection,pin:File,_root:File,path:PathBuf,identity:String,fresh:bool}
impl PinnedDb {
 fn verify(&self)->Result<()> {
  let h=inspect_opened_file_handle(&self.pin).map_err(|_|"Unsafe local shelf database handle")?;
  if !same_path(&h.final_path,&self.path)||h.identity_key()!=self.identity||h.byte_len>MAX_DB_BYTES{return Err("Local shelf database identity or size changed".into())}
  Ok(())
 }
}
impl ShelfStore {
 pub fn new(profile:PathBuf)->Self{Self{profile,serial:Arc::new(Mutex::new(()))}}
 fn root(&self,create:bool)->Result<Option<PathBuf>>{
  let profile=canonical_local_disk_dir(&self.profile,"Library profile").map_err(|_|"Local library profile unavailable")?;
  let path=profile.join(ROOT_NAME);
  match fs::symlink_metadata(&path){
   Ok(_)=>{},
   Err(e) if e.kind()==std::io::ErrorKind::NotFound&&!create=>return Ok(None),
   Err(e) if e.kind()==std::io::ErrorKind::NotFound=>fs::create_dir(&path).map_err(|_|"Could not create separate library")?,
   Err(_)=>return Err("Could not inspect separate library".into()),
  }
  let root=canonical_local_disk_dir(&path,"Longform library").map_err(|_|"Unsafe library directory")?;
  if !same_path(&root,&path)||!path_strictly_inside_root(&root,&profile){return Err("Library escaped profile".into())}
  Ok(Some(root))
 }
 fn database(&self,write:bool)->Result<Option<PinnedDb>>{
  let Some(root)=self.root(write)? else{return Ok(None)};
  let root_pin=pin_directory(&root)?;
  // Only this database is expected outside an active transaction. Unexpected
  // journal/WAL/SHM files are a recovery HOLD, never silently removed or opened.
  for entry in fs::read_dir(&root).map_err(|_|"Cannot inspect shelf database directory")? {
   if entry.map_err(|_|"Cannot inspect shelf database directory")?.file_name()!=DB_NAME{return Err("Unexpected shelf file or interrupted transaction; recovery review required".into())}
  }
  let path=root.join(DB_NAME);
  #[cfg(windows)]
  {
   use std::os::windows::fs::OpenOptionsExt;
   let exists=match fs::symlink_metadata(&path){
    Ok(m)=>{if !m.is_file()||is_reparse_metadata(&m)||m.len()>MAX_DB_BYTES{return Err("Unsafe local shelf database".into())}true},
    Err(e) if e.kind()==std::io::ErrorKind::NotFound=>false,
    Err(_)=>return Err("Cannot inspect local shelf database".into()),
   };
   if !exists&&!write{return Ok(None)}
   let mut opts=OpenOptions::new();opts.read(true).write(write).share_mode(3).custom_flags(0x00200000);
   if !exists{opts.create_new(true);}
   let pin=opts.open(&path).map_err(|_|"Cannot pin local shelf database")?;
   let h=inspect_opened_file_handle(&pin).map_err(|_|"Unsafe local shelf database handle")?;
   if !same_path(&h.final_path,&path)||h.byte_len>MAX_DB_BYTES{return Err("Local shelf database escaped profile or size budget".into())}
   if h.byte_len==0&&!write{return Ok(None)}
   // Existing verified file only. Pin disallows delete sharing so SQLite opens
   // the same path while the verified ordinary file cannot be replaced.
   let flags=if write{OpenFlags::SQLITE_OPEN_READ_WRITE}else{OpenFlags::SQLITE_OPEN_READ_ONLY}|OpenFlags::SQLITE_OPEN_NOFOLLOW;
   let conn=Connection::open_with_flags(&path,flags).map_err(|_|"Cannot safely open local shelf database")?;
   conn.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA foreign_keys=ON; PRAGMA busy_timeout=1000;").map_err(|_|"Cannot configure local shelf database")?;
   let version:i64=conn.query_row("PRAGMA user_version",[],|r|r.get(0)).map_err(|_|"Cannot read shelf version")?;
   let app:i64=conn.query_row("PRAGMA application_id",[],|r|r.get(0)).map_err(|_|"Cannot read shelf identity")?;
   let fresh=version==0&&app==0&&write&&h.byte_len==0;
   if !fresh {
    if version!=1||app!=APP_ID{return Err("Unknown local shelf database version".into())}
    let schema:Vec<(String,String,String)>={
      let mut stmt=conn.prepare("SELECT type,name,sql FROM sqlite_master WHERE name NOT LIKE 'sqlite_%'").map_err(|_|"Cannot inspect shelf schema")?;
      let rows=stmt.query_map([],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).map_err(|_|"Cannot inspect shelf schema")?;
      rows.collect::<std::result::Result<Vec<_>,_>>().map_err(|_|"Cannot inspect shelf schema")?
    };
    if schema!=vec![("table".into(),"editions".into(),SCHEMA.into())]{return Err("Unexpected shelf database schema".into())}
   }
   if write {
    let mode:String=conn.query_row("PRAGMA journal_mode=DELETE",[],|r|r.get(0)).map_err(|_|"Cannot set shelf transaction mode")?;
    if !mode.eq_ignore_ascii_case("delete"){return Err("Unexpected shelf journal mode".into())}
    let page:i64=conn.query_row("PRAGMA page_size",[],|r|r.get(0)).map_err(|_|"Cannot check shelf page size")?;
    if page!=4096{return Err("Unexpected shelf database page size".into())}
    conn.execute_batch("PRAGMA synchronous=FULL; PRAGMA max_page_count=153600;").map_err(|_|"Cannot set shelf transaction limits")?;
   }else{conn.execute_batch("PRAGMA query_only=ON;").map_err(|_|"Cannot set read-only shelf mode")?;}
   let db=PinnedDb{conn,pin,_root:root_pin,path,identity:h.identity_key(),fresh};db.verify()?;
   Ok(Some(db))
  }
  #[cfg(not(windows))]
  {let _=(root_pin,path);Err("Safe local shelf currently supported on Windows only".into())}
 }
 pub fn list(&self)->Result<ShelfListing>{
  let _lock=self.serial.try_lock().map_err(|_|"Longform library busy")?;
  let Some(db)=self.database(false)? else{return Ok(empty())};
  let (count,used)=usage(&db.conn)?;
  let mut q=db.conn.prepare("SELECT sha256,bytes,metadata,length(original),length(CAST(metadata AS BLOB)) FROM editions WHERE length(CAST(metadata AS BLOB)) BETWEEN 1 AND 131072 ORDER BY sha256").map_err(|_|"Cannot list shelf metadata")?;
  let mut rows=q.query([]).map_err(|_|"Cannot list shelf metadata")?;
  let mut books=Vec::with_capacity(count);
  while let Some(r)=rows.next().map_err(|_|"Cannot read shelf metadata")? {
   let row_len:i64=r.get(4).map_err(|_|"Invalid metadata size")?;
   if row_len<1||row_len>MAX_METADATA as i64{return Err("Stored shelf metadata exceeds limits".into())}
   let id:String=r.get(0).map_err(|_|"Invalid edition identity")?;
   let n:i64=r.get(1).map_err(|_|"Invalid original size")?;
   let actual:i64=r.get(3).map_err(|_|"Invalid original size")?;
   let json:String=r.get(2).map_err(|_|"Invalid shelf metadata")?;
   if n!=actual{return Err("Stored shelf metadata identity mismatch".into())}
   let meta=decode_metadata(&json,&id,n)?;
   books.push(meta);
  }
  if books.len()!=count{return Err("Shelf count changed".into())}
  books.sort_by(|a,b|a.title.cmp(&b.title).then(a.sha256.cmp(&b.sha256)));db.verify()?;
  Ok(ShelfListing{books,used_bytes:used,pending_count:0,max_bytes:MAX_BYTES,max_books:MAX_BOOKS})
 }
 pub fn add(&self,bytes:&[u8])->Result<AddResult>{self.add_impl(bytes,false)}
 fn add_impl(&self,bytes:&[u8],fail_before_commit:bool)->Result<AddResult>{
  let _lock=self.serial.try_lock().map_err(|_|"Longform library busy")?;
  let edition=longform_epub::inspect_epub(bytes)?;
  let id=edition.original_sha256;
  let meta=longform_epub::catalog_metadata(bytes)?;
  if meta.sha256!=id{return Err("Edition identity changed".into())}
  let json=serde_json::to_string(&meta).map_err(|_|"Cannot encode shelf metadata")?;
  if json.len()>MAX_METADATA{return Err("Shelf metadata exceeds storage limits".into())}
  let mut db=self.database(true)?.ok_or("Local shelf unavailable")?;
  db.verify()?;
  let tx=db.conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|_|"Cannot begin shelf transaction")?;
  if db.fresh {
   tx.execute_batch(&format!("{SCHEMA}; PRAGMA application_id={APP_ID}; PRAGMA user_version=1;")).map_err(|_|"Cannot initialize shelf schema")?;
  }
  let (count,used)=usage(&tx)?;
  let existing:Option<(i64,i64,i64)>=tx.query_row("SELECT bytes,length(original),length(CAST(metadata AS BLOB)) FROM editions WHERE sha256=?1",[&id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional().map_err(|_|"Cannot inspect existing edition")?;
  if let Some((n,actual,ml))=existing{
   if n!=bytes.len() as i64||actual!=n||ml<1||ml>MAX_METADATA as i64{return Err("Stored edition size mismatch".into())}
   let (stored,stored_json):(Vec<u8>,String)=tx.query_row("SELECT original,metadata FROM editions WHERE sha256=?1",[&id],|r|Ok((r.get(0)?,r.get(1)?))).map_err(|_|"Cannot verify existing edition")?;
   if stored!=bytes||decode_metadata(&stored_json,&id,n)?!=meta{return Err("Stored edition does not match selected original or metadata".into())}
   tx.commit().map_err(|_|"Cannot finish duplicate check")?;db.verify()?;
   return Ok(AddResult{sha256:id,duplicate:true})
  }
  if !capacity_available(count,used,bytes.len() as u64){return Err("Local beta library limit reached (32 books / 512 MiB)".into())}
  tx.execute("INSERT INTO editions(sha256,bytes,metadata,original) VALUES(?1,?2,?3,?4)",params![id,bytes.len() as i64,json,bytes]).map_err(|_|"Could not insert exact original")?;
  if fail_before_commit{return Err("Injected failure before commit (no book admitted)".into())}
  tx.commit().map_err(|_|"Cannot commit exact original")?;db.verify()?;
  Ok(AddResult{sha256:id,duplicate:false})
 }
 pub fn reopen(&self,id:&str)->Result<longform_preview::Prepared>{
  if !valid_id(id){return Err("Invalid edition ID".into())}
  let _lock=self.serial.try_lock().map_err(|_|"Longform library busy")?;
  let db=self.database(false)?.ok_or("Local library is empty")?;
  usage(&db.conn)?;
  let (n,actual,ml):(i64,i64,i64)=db.conn.query_row("SELECT bytes,length(original),length(CAST(metadata AS BLOB)) FROM editions WHERE sha256=?1",[id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).map_err(|_|"Stored edition unavailable")?;
  if n!=actual||n<1||n>longform_epub::ARCHIVE_MAX as i64||ml<1||ml>MAX_METADATA as i64{return Err("Stored edition exceeds limits".into())}
  let (bytes,json):(Vec<u8>,String)=db.conn.query_row("SELECT original,metadata FROM editions WHERE sha256=?1",[id],|r|Ok((r.get(0)?,r.get(1)?))).map_err(|_|"Cannot read stored edition")?;
  db.verify()?;
  let current=longform_epub::catalog_metadata(&bytes)?;
  let stored=decode_metadata(&json,id,n)?;
  if bytes.len()!=n as usize||current.sha256!=id||current!=stored{return Err("Stored original identity or metadata mismatch".into())}
  longform_preview::inspect_selected_bytes(bytes)
 }
}
fn capacity_available(count:usize,used:u64,new_bytes:u64)->bool{
 count<MAX_BOOKS&&new_bytes>0&&new_bytes<=longform_epub::ARCHIVE_MAX as u64&&used.saturating_add(new_bytes)<=MAX_BYTES
}
fn usage(conn:&Connection)->Result<(usize,u64)>{
 let (n,bytes,actual):(i64,i64,i64)=conn.query_row("SELECT count(*),coalesce(sum(bytes),0),coalesce(sum(length(original)),0) FROM editions",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).map_err(|_|"Cannot read shelf capacity")?;
 if n<0||n>MAX_BOOKS as i64||bytes<0||bytes>MAX_BYTES as i64||actual!=bytes{return Err("Stored shelf capacity exceeds beta limits".into())}
 Ok((n as usize,bytes as u64))
}
fn empty()->ShelfListing{ShelfListing{books:vec![],used_bytes:0,pending_count:0,max_bytes:MAX_BYTES,max_books:MAX_BOOKS}}
#[cfg(windows)]
fn pin_directory(root:&Path)->Result<File>{
 use std::os::windows::{fs::OpenOptionsExt,io::AsRawHandle,ffi::OsStringExt};
 #[link(name="kernel32")]
 extern "system" {fn GetFinalPathNameByHandleW(h:*mut std::ffi::c_void,b:*mut u16,n:u32,flags:u32)->u32;}
 let f=OpenOptions::new().read(true).access_mode(0x00100081).share_mode(3).custom_flags(0x02200000).open(root).map_err(|_|"Could not pin local library directory")?;
 let m=f.metadata().map_err(|_|"Could not check pinned directory")?;
 if !m.is_dir()||is_reparse_metadata(&m){return Err("Unsafe pinned directory".into())}
 let mut buf=vec![0u16;32768];let len=unsafe{GetFinalPathNameByHandleW(f.as_raw_handle(),buf.as_mut_ptr(),buf.len() as u32,0)};
 if len==0||len as usize>=buf.len(){return Err("Could not verify pinned directory path".into())}
 let resolved=strip_windows_verbatim(PathBuf::from(std::ffi::OsString::from_wide(&buf[..len as usize])));
 if !same_path(&resolved,root){return Err("Pinned directory path mismatch".into())}
 Ok(f)
}
#[cfg(not(windows))]
fn pin_directory(_root:&Path)->Result<File>{Err("Safe local shelf currently supported on Windows only".into())}

#[cfg(all(test,windows))]
mod tests {
 use super::*;
 use std::io::Write;
 fn fixture()->Vec<u8>{
  let mut w=zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
  let o=zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
  for (name,text) in [
    ("mimetype","application/epub+zip"),
    ("META-INF/container.xml",r#"<container><rootfiles><rootfile full-path="book.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#),
    ("book.opf",r#"<package><metadata><title>Fictional shelf test</title><creator>Fixture</creator><rights>Unassessed</rights></metadata><manifest><item id="c" href="c.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="c"/></spine></package>"#),
    ("c.xhtml",r#"<html><body><h1>Chapter</h1><p>Original text.</p></body></html>"#)
  ]{w.start_file(name,o).unwrap();w.write_all(text.as_bytes()).unwrap()}
  w.finish().unwrap().into_inner()
 }
 #[test]
 fn admission_duplicate_atomic_restart_and_no_author_mutation(){
   let base=std::env::temp_dir().join(format!("pm-shelf-test-{}",uuid::Uuid::new_v4()));
   fs::create_dir(&base).unwrap();
   let profile=base.join("profile");fs::create_dir(&profile).unwrap();
   let author=profile.join("author.sqlite");fs::write(&author,b"sentinel").unwrap();
   let input=base.join("original.epub");let bytes=fixture();fs::write(&input,&bytes).unwrap();
   let owner="aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa";let store=longform_preview::PreviewStore::default();
   let (work,caller)=store.begin(owner.into()).unwrap();
   let h=work.finish(Ok(Some(longform_preview::inspect_selected_bytes(bytes.clone()).unwrap()))).unwrap().unwrap();
   caller.complete();
   assert!(store.admission_bytes("bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb",&h.session).is_err());
   assert!(store.admission_bytes(owner,"false").is_err());
   let verified=store.admission_bytes(owner,&h.session).unwrap();
   let lib=ShelfStore::new(profile.clone());
   assert_eq!(lib.list().unwrap().books.len(),0);
   assert!(!profile.join(ROOT_NAME).exists());
   assert!(lib.add_impl(&verified,true).is_err());
   let failed=lib.list().unwrap();assert_eq!(failed.books.len(),0);assert_eq!(failed.pending_count,0);
   let added=lib.add(&verified).unwrap();assert!(!added.duplicate);
   assert_eq!(added.sha256,h.sha256);assert!(lib.add(&verified).unwrap().duplicate);
   let books=lib.list().unwrap();assert_eq!(books.books.len(),1);assert_eq!(books.books[0].title.as_deref(),Some("Fictional shelf test"));
   assert_eq!(books.books[0].rights_statement.as_deref(),Some("Unassessed"));assert!(books.books[0].age_suggestion.is_none());
   store.close(owner).unwrap();assert!(store.admission_bytes(owner,&h.session).is_err());
   let reopened=ShelfStore::new(profile.clone());
   assert!(reopened.reopen("../invalid").is_err());
   let (work,caller)=store.begin("bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".into()).unwrap();
   let h2=work.finish(Ok(Some(reopened.reopen(&added.sha256).unwrap()))).unwrap().unwrap();caller.complete();
   assert_eq!(h2.sha256,h.sha256);assert!(store.chapter(&h2.session,0,0).unwrap().text_blocks.iter().any(|x|x=="Original text."));
   assert_eq!(fs::read(&author).unwrap(),b"sentinel");assert_eq!(fs::read(&input).unwrap(),bytes);
   let conn=rusqlite::Connection::open(profile.join(ROOT_NAME).join(DB_NAME)).unwrap();
   let stored:Vec<u8>=conn.query_row("SELECT original FROM editions WHERE sha256=?1",[&added.sha256],|r|r.get(0)).unwrap();
   assert_eq!(stored,bytes);
   // Tampering same-sized stored BLOB is detected at reopen and duplicate Add.
   let mut bad=stored.clone();bad[0]^=1;
   conn.execute("UPDATE editions SET original=?1 WHERE sha256=?2",params![bad,&added.sha256]).unwrap();
   drop(conn);
   assert!(reopened.reopen(&added.sha256).is_err());
   assert!(reopened.add(&verified).is_err());
   // Test-owned temporary tree intentionally retained for evidence; no recursive deletion.
 }

 #[test]
 fn declared_capacity_and_unknown_schema_fail_closed(){
   assert!(capacity_available(31,MAX_BYTES-1,1));
   assert!(!capacity_available(31,MAX_BYTES-1,2));
   assert!(!capacity_available(32,0,1));
   assert!(!capacity_available(0,u64::MAX,1));
   let c=Connection::open_in_memory().unwrap();c.execute_batch(SCHEMA).unwrap();
   for i in 0..MAX_BOOKS {
    let id=format!("{i:064x}");c.execute("INSERT INTO editions VALUES(?1,1,'{}',X'00')",[id]).unwrap();
   }
   assert_eq!(usage(&c).unwrap(),(MAX_BOOKS,MAX_BOOKS as u64));
   c.execute("INSERT INTO editions VALUES(?1,1,'{}',X'00')",[format!("{:064x}",MAX_BOOKS)]).unwrap();
   assert!(usage(&c).is_err());
   let root=std::env::temp_dir().join(format!("pm-shelf-schema-{}",uuid::Uuid::new_v4()));
   fs::create_dir(&root).unwrap();let folder=root.join(ROOT_NAME);fs::create_dir(&folder).unwrap();
   let alien=Connection::open(folder.join(DB_NAME)).unwrap();alien.execute_batch("CREATE TABLE other(x TEXT); PRAGMA user_version=1;").unwrap();drop(alien);
   assert!(ShelfStore::new(root.clone()).list().is_err());
   let recovery=folder.join("editions.sqlite-journal");fs::write(&recovery,b"held").unwrap();
   assert!(ShelfStore::new(root).list().unwrap_err().contains("recovery"));
   assert_eq!(fs::read(recovery).unwrap(),b"held");
 }

 fn tampered_metadata_fixture()->(ShelfStore,PathBuf,Vec<u8>,String,serde_json::Value){
   let root=std::env::temp_dir().join(format!("pm-shelf-meta-{}",uuid::Uuid::new_v4()));
   fs::create_dir(&root).unwrap();let shelf=ShelfStore::new(root.clone());let bytes=fixture();
   let id=shelf.add(&bytes).unwrap().sha256;
   let db=root.join(ROOT_NAME).join(DB_NAME);
   let conn=Connection::open(&db).unwrap();
   let json:String=conn.query_row("SELECT metadata FROM editions WHERE sha256=?1",[&id],|r|r.get(0)).unwrap();
   (shelf,db,bytes,id,serde_json::from_str(&json).unwrap())
 }
 fn set_metadata(db:&Path,id:&str,value:&serde_json::Value){
   let conn=Connection::open(db).unwrap();
   conn.execute("UPDATE editions SET metadata=?1 WHERE sha256=?2",params![serde_json::to_string(value).unwrap(),id]).unwrap();
 }
 #[test]
 fn tampered_unknown_metadata_rejected_all_paths(){
    let (shelf,db,bytes,id,mut value)=tampered_metadata_fixture();
    value["unexpected"]=serde_json::json!("not part of source");
    set_metadata(&db,&id,&value);
    assert!(shelf.list().is_err(),"unknown stored metadata escaped list");
    assert!(shelf.reopen(&id).is_err(),"unknown stored metadata escaped reopen");
    assert!(shelf.add(&bytes).is_err(),"unknown stored metadata escaped duplicate");
 }
 #[test]
 fn tampered_excess_creators_and_text_rejected_all_paths(){
    let (shelf,db,bytes,id,mut value)=tampered_metadata_fixture();
    let original=value.clone();
    value["creators"]=serde_json::json!(vec!["author";65]);
    set_metadata(&db,&id,&value);
    assert!(shelf.list().is_err(),"creator count escaped list");
    assert!(shelf.reopen(&id).is_err());
    assert!(shelf.add(&bytes).is_err());
    value=original.clone();value["title"]=serde_json::json!("x".repeat(65537));
    set_metadata(&db,&id,&value);
    assert!(shelf.list().is_err(),"text byte limit escaped list");
    assert!(shelf.reopen(&id).is_err());
    assert!(shelf.add(&bytes).is_err());
    value=original.clone();value["age_suggestion"]=serde_json::json!("unverified age");
    set_metadata(&db,&id,&value);assert!(shelf.list().is_err());
    value=original.clone();value["creators"]=serde_json::json!(vec!["author";64]);
    set_metadata(&db,&id,&value);assert_eq!(shelf.list().unwrap().books[0].creators.len(),64);
    assert!(shelf.reopen(&id).is_err()); // bounded cached metadata still unverified
    value=original.clone();value["creators"]=serde_json::json!([""]);
    set_metadata(&db,&id,&value);assert!(shelf.list().is_err());
    value=original;value["title"]=serde_json::json!("not  normalized");
    set_metadata(&db,&id,&value);assert!(shelf.list().is_err());

 }
}
