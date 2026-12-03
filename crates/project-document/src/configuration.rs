use crate::{
    DocumentError, Result, StudioDocument,
    catalog::{self, Operation, commit, operation, query, request_digest, text},
    midi,
};
use heron_dsp_runtime::tempo::TempoMap;
use heron_project_storage::Value;

pub const PROJECT_SAMPLE_RATES: [u32; 6] = [44_100, 48_000, 88_200, 96_000, 176_400, 192_000];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StudioConfiguration {
    pub name: String,
    pub sample_rate: u32,
    pub aggregate_waveform: bool,
}

impl StudioDocument {
    pub fn configuration(&self) -> Result<StudioConfiguration> {
        let tx = self.working.db().read_transaction()?;
        let rows = query(
            tx.connection(),
            "SELECT c.name,c.sample_rate,c.aggregate_waveform FROM studio_configuration_edit c JOIN musical_edit e ON e.id=c.edit_id WHERE e.visible=1 ORDER BY e.revision DESC LIMIT 1",
            [],
        )?;
        let Some(row) = rows.first() else {
            return Ok(StudioConfiguration {
                name: self
                    .path()
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                sample_rate: 48_000,
                aggregate_waveform: false,
            });
        };
        Ok(StudioConfiguration {
            name: row[0]
                .to_text()
                .ok_or(DocumentError::InvalidDocument)?
                .into(),
            sample_rate: row[1]
                .as_int()
                .and_then(|v| u32::try_from(v).ok())
                .ok_or(DocumentError::InvalidDocument)?,
            aggregate_waveform: row[2].as_int() == Some(1),
        })
    }

    pub fn set_configuration(
        &mut self,
        v: &StudioConfiguration,
        numerator: u8,
        denominator: u8,
        expected: i64,
        op: &str,
    ) -> Result<i64> {
        if v.name.trim().is_empty() || !PROJECT_SAMPLE_RATES.contains(&v.sample_rate) {
            return Err(DocumentError::InvalidCommand);
        }
        let digest = request_digest(
            b"studio-configuration",
            expected,
            &[
                v.name.as_bytes(),
                &v.sample_rate.to_le_bytes(),
                &[u8::from(v.aggregate_waveform), numerator, denominator],
            ],
        );
        self.working.edit(catalog::revision,|db|{
            let tx=db.transaction()?;
            let rev=match operation(&tx,op,expected,&digest)? { Operation::Replay(rev)=>return Ok(rev),Operation::Apply(rev)=>rev };
            let map=midi::tempo_map(&tx)?;
            let mut signatures=map.time_signature_events().to_vec();
            signatures[0].numerator=numerator;
            signatures[0].denominator=denominator;
            let next=TempoMap::new(map.tempo_events().to_vec(),signatures).map_err(|_|DocumentError::InvalidCommand)?;
            midi::insert_edit(&tx,rev,op,(map!=next).then_some(&next))?;
            query(tx.connection(),"INSERT INTO studio_configuration_edit(edit_id,name,sample_rate,aggregate_waveform) VALUES(?1,?2,?3,?4)",[text(op),text(&v.name),Value::from_i64(i64::from(v.sample_rate)),Value::from_i64(i64::from(v.aggregate_waveform))])?;
            commit(tx,op,&digest,rev)
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::OpenMode;

    #[test]
    fn settings_and_initial_meter_are_one_undoable_saved_edit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Band.hrs");
        let root = dir.path().join("recovery");
        let mut doc = StudioDocument::create(&path, &root).unwrap();
        let before = doc.configuration().unwrap();
        let after = StudioConfiguration {
            name: "Rehearsal".into(),
            sample_rate: 96_000,
            aggregate_waveform: true,
        };
        let rev = doc.set_configuration(&after, 7, 8, 0, "configure").unwrap();
        assert_eq!(
            doc.set_configuration(&after, 7, 8, 0, "configure").unwrap(),
            rev
        );
        assert!(doc.set_configuration(&after, 7, 3, rev, "bad").is_err());
        assert_eq!(doc.revision().unwrap(), rev);
        let rev = doc.undo(rev, "undo").unwrap();
        assert_eq!(doc.configuration().unwrap(), before);
        assert_eq!(
            doc.musical_arrangement().unwrap().time_signature_events[0].numerator,
            4
        );
        doc.redo(rev, "redo").unwrap();
        doc.save().unwrap();
        drop(doc);
        let doc = StudioDocument::open(&path, &root, OpenMode::Ask).unwrap();
        assert_eq!(doc.configuration().unwrap(), after);
        let meter = doc.musical_arrangement().unwrap().time_signature_events[0];
        assert_eq!((meter.numerator, meter.denominator), (7, 8));
    }
}
