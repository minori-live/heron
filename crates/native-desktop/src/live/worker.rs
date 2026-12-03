use heron_project_document::{
    DocumentError, OpenMode,
    live::{
        CapturePreview, CaptureSelection, Field, FieldValue, LiveActivation, LiveDocument,
        LiveEdit, LiveLayer, LivePerformance,
    },
};
use std::{collections::BTreeMap, path::PathBuf, sync::mpsc, thread};
use tokio::sync::oneshot;

type DocResult<T> = Result<T, DocumentError>;
type Job = Box<dyn FnOnce(&mut OpenDocument) + Send>;

#[derive(Clone)]
pub(super) struct Worker(mpsc::SyncSender<Job>);

pub(super) struct OpenDocument {
    pub document: Option<LiveDocument>,
    pub layer: String,
    performance: Option<(u64, LivePerformance)>,
    overlay: BTreeMap<Field, FieldValue>,
    preview: Option<CapturePreview>,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct CaptureRow {
    pub field: Field,
    pub stored: Option<FieldValue>,
    pub observed: FieldValue,
    pub owner: String,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct State {
    pub layer: String,
    pub layers: Vec<LiveLayer>,
    pub overrides: BTreeMap<String, u64>,
    pub rig: LiveActivation,
    pub dirty: bool,
    pub history: (bool, bool),
    pub running: bool,
    pub pending: usize,
    pub preview: Vec<CaptureRow>,
}

impl Worker {
    pub async fn open(
        path: PathBuf,
        recovery: PathBuf,
        mode: Option<OpenMode>,
    ) -> Result<(Self, State), crate::document::OpenError> {
        let (tx, rx) = mpsc::sync_channel::<Job>(1);
        let (ready, wait) = oneshot::channel::<Result<State, crate::document::OpenError>>();
        thread::Builder::new()
            .name("heron-live-document".into())
            .spawn(move || {
                let opened = match mode {
                    Some(mode) => LiveDocument::open(&path, &recovery, mode),
                    None => LiveDocument::create(&path, &recovery),
                };
                let result = opened.and_then(|doc| {
                    let doc = OpenDocument {
                        document: Some(doc),
                        layer: "project".into(),
                        performance: None,
                        preview: None,
                        overlay: BTreeMap::new(),
                    };
                    let state = doc.state()?;
                    Ok((doc, state))
                });
                match result {
                    Ok((mut doc, state)) => {
                        if ready.send(Ok(state)).is_ok() {
                            for job in rx {
                                job(&mut doc)
                            }
                        }
                    }
                    Err(err) => {
                        let _ = ready.send(Err(err.into()));
                    }
                }
            })
            .map_err(|e| crate::document::OpenError::Failed(e.to_string()))?;
        let state = wait.await.map_err(|_| {
            crate::document::OpenError::Failed("Live document worker stopped".into())
        })??;
        Ok((Self(tx), state))
    }

    pub async fn with<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut OpenDocument) -> DocResult<T> + Send + 'static,
    ) -> Result<T, String> {
        let (tx, rx) = oneshot::channel();
        self.0
            .try_send(Box::new(move |d| {
                let _ = tx.send(f(d).map_err(|e| e.to_string()));
            }))
            .map_err(|e| e.to_string())?;
        rx.await
            .map_err(|_| "Live document worker stopped before acknowledgement".to_owned())?
    }
}

impl OpenDocument {
    pub fn doc(&self) -> DocResult<&LiveDocument> {
        self.document.as_ref().ok_or(DocumentError::InvalidCommand)
    }
    fn doc_mut(&mut self) -> DocResult<&mut LiveDocument> {
        self.document.as_mut().ok_or(DocumentError::InvalidCommand)
    }
    pub fn state(&self) -> DocResult<State> {
        let doc = self.doc()?;
        let mut rig = doc.activation(&self.layer)?;
        let preview = self
            .preview
            .as_ref()
            .map(|p| {
                p.fields()
                    .map(|(f, v, owner)| CaptureRow {
                        field: f.clone(),
                        stored: rig.fields.get(f).map(|r| r.value.clone()),
                        observed: v.clone(),
                        owner: owner.into(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        for (f, value) in &self.overlay {
            rig.fields
                .entry(f.clone())
                .and_modify(|r| r.value = value.clone())
                .or_insert_with(|| heron_project_document::live::ResolvedField {
                    owner: "project".into(),
                    value: value.clone(),
                });
        }
        Ok(State {
            layer: self.layer.clone(),
            layers: doc.layers()?,
            overrides: doc.override_counts()?,
            rig,
            dirty: doc.has_edits(),
            history: doc.available_history()?,
            running: self.performance.is_some(),
            pending: self
                .performance
                .as_ref()
                .map_or(0, |(_, p)| p.change_count()),
            preview,
        })
    }
    pub fn edit(&mut self, expected: i64, op: &str, edits: &[LiveEdit]) -> DocResult<()> {
        self.doc_mut()?.edit(expected, op, edits)?;
        Ok(())
    }
    pub fn history(&mut self, expected: i64, op: &str, redo: bool) -> DocResult<()> {
        let d = self.doc_mut()?;
        if redo {
            d.redo(expected, op)?;
        } else {
            d.undo(expected, op)?;
        }
        if !self.doc()?.layers()?.iter().any(|l| l.id == self.layer) {
            self.layer = "project".into();
        }
        Ok(())
    }
    pub fn save(&mut self) -> DocResult<()> {
        self.doc_mut()?.save()
    }
    pub fn save_copy(&mut self, path: &std::path::Path) -> DocResult<()> {
        self.doc_mut()?.save_copy(path)
    }
    pub fn stop(&mut self, discard: bool) -> DocResult<()> {
        if let Some((generation, p)) = &mut self.performance {
            p.acknowledge_stop(
                self.document
                    .as_mut()
                    .ok_or(DocumentError::InvalidCommand)?,
                *generation,
                discard,
            )?;
        }
        self.performance = None;
        self.overlay.clear();
        self.preview = None;
        Ok(())
    }
    pub fn activated(&mut self, layer: String, generation: u64, expected: i64) -> DocResult<()> {
        self.stop(false)?;
        let p = self
            .doc_mut()?
            .acknowledge_activation(&layer, generation, expected)?;
        self.performance = Some((generation, p));
        self.layer = layer;
        Ok(())
    }
    pub fn observe(&mut self, field: Field, value: FieldValue) -> DocResult<()> {
        let (generation, p) = self
            .performance
            .as_mut()
            .ok_or(DocumentError::InvalidCommand)?;
        p.observe(
            self.document
                .as_ref()
                .ok_or(DocumentError::InvalidCommand)?,
            *generation,
            field.clone(),
            value.clone(),
        )?;
        self.overlay.insert(field, value);
        Ok(())
    }
    pub fn preview(&mut self) -> DocResult<()> {
        self.preview = Some(
            self.performance
                .as_ref()
                .ok_or(DocumentError::InvalidCommand)?
                .1
                .preview(self.doc()?)?,
        );
        Ok(())
    }
    pub fn capture(
        &mut self,
        selection: Vec<CaptureSelection>,
        operation: String,
    ) -> DocResult<()> {
        self.performance
            .as_mut()
            .ok_or(DocumentError::InvalidCommand)?
            .1
            .capture(
                self.document
                    .as_mut()
                    .ok_or(DocumentError::InvalidCommand)?,
                self.preview.as_ref().ok_or(DocumentError::InvalidCommand)?,
                &selection,
                &operation,
            )?;
        self.preview = None;
        Ok(())
    }
    pub fn discard(&mut self) -> DocResult<()> {
        if self.performance.is_some() {
            return Err(DocumentError::InvalidCommand);
        }
        self.document
            .take()
            .ok_or(DocumentError::InvalidCommand)?
            .discard()
    }
}
