//! The completions an extension offers itself (`Extension::completions`), for a file
//! no language server serves. They come as a server's reply would, some time after
//! they were asked for, and are taken in as one.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, channel};

use fg_core::Document;
use syntax::{CompletionQuestion, OfferedCompletion, OfferedKind};

use crate::lsp_client::{ResponseError, Waker};

/// Asks for what fits at `byte` of `doc`; `None` if no extension has completions in
/// its language. `wake` is called with the answer there.
pub(super) fn ask(doc: &Document, byte: usize, wake: Option<Waker>) -> Option<Receiver<Result<serde_json::Value, ResponseError>>> {
    static LAST: AtomicU64 = AtomicU64::new(0);
    static ANSWERING: Mutex<()> = Mutex::new(());

    let language = doc.language.filter(|language| syntax::has_completions(*language))?;
    let (file, buffer) = (doc.path.clone(), doc.buffer.clone());
    let this = LAST.fetch_add(1, Ordering::SeqCst) + 1;
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        // One at a time. Words begun while another was answered are over by now, but
        // for the last.
        let answering = ANSWERING.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if LAST.load(Ordering::SeqCst) == this {
            let source = buffer.to_string();
            let question = CompletionQuestion { language_id: language.id(), file: &file, source: &source, byte };
            let items: Vec<lsp_types::CompletionItem> = syntax::completions(&question).into_iter().map(as_from_a_server).collect();
            let _ = tx.send(Ok(serde_json::to_value(items).unwrap_or_default()));
        }
        drop((answering, tx));
        if let Some(wake) = wake {
            wake();
        }
    });
    Some(rx)
}

fn as_from_a_server(offered: OfferedCompletion) -> lsp_types::CompletionItem {
    let kind = match offered.kind {
        OfferedKind::Function => lsp_types::CompletionItemKind::FUNCTION,
        OfferedKind::Field => lsp_types::CompletionItemKind::FIELD,
        OfferedKind::Keyword => lsp_types::CompletionItemKind::KEYWORD,
        OfferedKind::Word => lsp_types::CompletionItemKind::TEXT,
    };
    lsp_types::CompletionItem {
        label: offered.label,
        detail: offered.detail,
        insert_text: offered.written,
        kind: Some(kind),
        ..Default::default()
    }
}
