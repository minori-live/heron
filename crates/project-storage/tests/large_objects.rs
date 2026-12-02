use heron_project_storage::{ProjectStorage, StorageTransaction, Value};
use std::{error::Error, fs::File};

fn query(tx: &StorageTransaction<'_>, sql: &str) -> Value {
    tx.connection()
        .prepare(sql)
        .unwrap()
        .run_collect_rows()
        .unwrap()
        .remove(0)
        .remove(0)
}

#[test]
fn sql_descriptors_pin_data_and_publish_together_with_business_rows() -> Result<(), Box<dyn Error>>
{
    let dir = tempfile::tempdir()?;
    let mut db = ProjectStorage::open_working(&dir.path().join("working"))?;
    let tx = db.schema_transaction()?;
    tx.connection()
        .execute("CREATE TABLE asset(oid INTEGER PRIMARY KEY)")?;
    tx.commit()?;
    let tx = db.transaction()?;
    tx.connection()
        .execute("INSERT INTO asset SELECT lo_from_bytea(23,x'01020304')")?;
    let reader = query(&tx, "SELECT lo_open(23,262144)").as_int().unwrap();
    let writer = query(&tx, "SELECT lo_open(23,131072)").as_int().unwrap();
    query(&tx, &format!("SELECT lo_lseek64({writer},1,0)"));
    query(&tx, &format!("SELECT lowrite({writer},x'ab')"));
    assert_eq!(
        query(&tx, &format!("SELECT loread({reader},4)")).to_blob(),
        Some([1, 2, 3, 4].as_slice())
    );
    assert_eq!(
        query(&tx, "SELECT lo_get(23)").to_blob(),
        Some([1, 0xab, 3, 4].as_slice())
    );
    tx.commit()?;
    let tx = db.transaction()?;
    tx.connection()
        .execute("DELETE FROM asset; SELECT lo_unlink(23)")?;
    tx.rollback()?;
    let snapshot = dir.path().join("single");
    db.snapshot_to(File::create(&snapshot)?)?;
    drop(db);
    let db = ProjectStorage::open_working(&snapshot)?;
    let tx = db.transaction()?;
    assert_eq!(
        query(&tx, "SELECT lo_get(oid) FROM asset").to_blob(),
        Some([1, 0xab, 3, 4].as_slice())
    );
    Ok(())
}

#[test]
fn media_ranges_and_overlays_share_one_object_and_preserve_snapshot_bytes()
-> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("container");
    std::fs::write(&path, b"headerAUDIOtail")?;
    let mut db = ProjectStorage::open_working(&dir.path().join("db"))?;
    db.set_media_source(File::open(path)?);
    let tx = db.transaction()?;
    let oid = tx.create_extent(6, 5)?;
    assert_eq!(tx.contiguous_extent(oid)?, Some((6, 5)));
    let reader = query(&tx, &format!("SELECT lo_open({oid},262144)"))
        .as_int()
        .unwrap();
    query(&tx, &format!("SELECT lo_put({oid},2,x'78')"));
    assert_eq!(tx.contiguous_extent(oid)?, None);
    assert_eq!(
        query(&tx, &format!("SELECT lo_get({oid})")).to_blob(),
        Some(b"AUxIO".as_slice())
    );
    let writer = query(&tx, &format!("SELECT lo_open({oid},131072)"))
        .as_int()
        .unwrap();
    query(&tx, &format!("SELECT lo_truncate64({writer},3)"));
    query(&tx, &format!("SELECT lo_truncate64({writer},5)"));
    assert_eq!(
        query(&tx, &format!("SELECT loread({reader},8)")).to_blob(),
        Some(b"AUDIO".as_slice())
    );
    assert_eq!(
        query(&tx, &format!("SELECT lo_get({oid})")).to_blob(),
        Some(b"AUx\0\0".as_slice())
    );
    tx.commit()?;
    Ok(())
}

#[test]
fn mvcc_readers_keep_old_bytes_and_stale_writers_cannot_commit() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let db = ProjectStorage::open_working(&dir.path().join("db"))?;
    let tx = db.transaction()?;
    query(&tx, "SELECT lo_from_bytea(19,x'11')");
    tx.commit()?;
    let reader = db.read_transaction()?;
    let stale = db.transaction()?;
    assert_eq!(
        query(&reader, "SELECT lo_get(19)").to_blob(),
        Some([0x11].as_slice())
    );
    assert_eq!(
        query(&stale, "SELECT lo_get(19)").to_blob(),
        Some([0x11].as_slice())
    );
    let tx = db.transaction()?;
    query(&tx, "SELECT lo_put(19,0,x'22')");
    tx.commit()?;
    assert_eq!(
        query(&reader, "SELECT lo_get(19)").to_blob(),
        Some([0x11].as_slice())
    );
    let write = stale.connection().execute("SELECT lo_put(19,0,x'33')");
    if write.is_ok() {
        assert!(stale.commit().is_err());
    } else {
        stale.rollback()?;
    }
    reader.rollback()?;
    let latest = db.transaction()?;
    assert_eq!(
        query(&latest, "SELECT lo_get(19)").to_blob(),
        Some([0x22].as_slice())
    );
    Ok(())
}

#[test]
fn sparse_offsets_and_export_authority_are_transaction_scoped() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let db = ProjectStorage::open_working(&dir.path().join("db"))?;
    let tx = db.transaction()?;
    query(&tx, "SELECT lo_from_bytea(7,x'01')");
    query(&tx, "SELECT lo_put(7,4294967298,x'02')");
    assert_eq!(
        query(&tx, "SELECT lo_get(7,4294967296,6)").to_blob(),
        Some([0, 0, 2].as_slice())
    );
    let fd = query(&tx, "SELECT lo_open(7,131072)").as_int().unwrap();
    query(&tx, &format!("SELECT lo_truncate64({fd},2)"));
    let output = dir.path().join("export");
    tx.allow_export(&output)?;
    let mut export = tx.connection().prepare("SELECT lo_export(7,?1)")?;
    export.bind_at(
        std::num::NonZeroUsize::MIN,
        Value::from_text(output.to_str().unwrap().to_owned()),
    )?;
    export.run_ignore_rows()?;
    drop(export);
    assert_eq!(std::fs::read(&output)?, [1, 0]);
    tx.commit()?;
    let tx = db.transaction()?;
    assert!(
        tx.connection()
            .execute(format!("SELECT loread({fd},1)"))
            .is_err()
    );
    assert!(tx.commit().is_err());
    let reader = db.read_transaction()?;
    assert!(
        reader
            .connection()
            .execute("SELECT lo_open(7,131072)")
            .is_err()
    );
    Ok(())
}

#[test]
fn interrupted_editor_recovers_committed_object_and_rolls_back_next_edit()
-> Result<(), Box<dyn Error>> {
    const WORKING: &str = "HERON_LO_CRASH_TEST_WORKING_FILE";
    if let Some(path) = std::env::var_os(WORKING) {
        let db = ProjectStorage::open_working(std::path::Path::new(&path))?;
        let tx = db.transaction()?;
        query(&tx, "SELECT lo_from_bytea(42,x'12')");
        tx.commit()?;
        let tx = db.transaction()?;
        query(&tx, "SELECT lo_put(42,0,x'ff')");
        std::process::exit(0);
    }
    let root = tempfile::tempdir()?;
    let working = root.path().join("working");
    let child = std::process::Command::new(std::env::current_exe()?)
        .args([
            "--exact",
            "interrupted_editor_recovers_committed_object_and_rolls_back_next_edit",
        ])
        .env(WORKING, &working)
        .status()?;
    assert!(child.success());
    let mut db = ProjectStorage::open_working(&working)?;
    let reader = db.read_transaction()?;
    assert_eq!(
        query(&reader, "SELECT lo_get(42)").to_blob(),
        Some([0x12].as_slice())
    );
    reader.rollback()?;
    db.snapshot_to(File::create(root.path().join("saved"))?)?;
    Ok(())
}
