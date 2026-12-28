// SPDX-License-Identifier: GPL-3.0-or-later

//! An app that does not read its answers is not read from either, so that
//! nothing piles up here.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use rmcp::RoleServer;
use rmcp::model::{ClientNotification, JsonRpcMessage, RequestId};
use rmcp::service::{RxJsonRpcMessage, TxJsonRpcMessage};
use rmcp::transport::Transport;
use tokio::sync::Notify;

/// With more than this waiting for an answer to be written, no more is read.
const MOST: usize = 16;

#[derive(Default)]
struct Waiting {
    /// Requests read and not answered yet.
    unanswered: HashSet<RequestId>,
    /// Messages being written.
    writing: usize,
}

#[derive(Default)]
struct Count {
    waiting: Mutex<Waiting>,
    /// A message was written.
    written: Notify,
}

impl Count {
    fn waiting(&self) -> MutexGuard<'_, Waiting> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn full(&self) -> bool {
        let w = self.waiting();
        w.unanswered.len() + w.writing > MOST
    }
}

/// One message being written, until this is dropped.
struct Writing(Arc<Count>);

impl Drop for Writing {
    fn drop(&mut self) {
        self.0.waiting().writing -= 1;
        self.0.written.notify_one();
    }
}

/// A transport that stops reading while too much is waiting.
pub struct Paced<T> {
    inner: T,
    count: Arc<Count>,
}

impl<T> Paced<T> {
    pub fn new(inner: T) -> Self {
        Paced {
            inner,
            count: Arc::default(),
        }
    }
}

impl<T: Transport<RoleServer>> Transport<RoleServer> for Paced<T> {
    type Error = T::Error;

    fn send(
        &mut self,
        item: TxJsonRpcMessage<RoleServer>,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send + 'static {
        let answered = match &item {
            JsonRpcMessage::Response(r) => Some(&r.id),
            JsonRpcMessage::Error(e) => e.id.as_ref(),
            _ => None,
        };
        {
            let mut waiting = self.count.waiting();
            if let Some(id) = answered {
                waiting.unanswered.remove(id);
            }
            waiting.writing += 1;
        }
        let writing = Writing(self.count.clone());
        let send = self.inner.send(item);
        async move {
            let _writing = writing;
            send.await
        }
    }

    async fn receive(&mut self) -> Option<RxJsonRpcMessage<RoleServer>> {
        while self.count.full() {
            self.count.written.notified().await;
        }
        let message = self.inner.receive().await;
        match &message {
            Some(JsonRpcMessage::Request(r)) => {
                self.count.waiting().unanswered.insert(r.id.clone());
            }
            // A cancelled request gets no answer.
            Some(JsonRpcMessage::Notification(n)) => {
                if let ClientNotification::CancelledNotification(c) = &n.notification
                    && let Some(id) = &c.params.request_id
                {
                    self.count.waiting().unanswered.remove(id);
                }
            }
            _ => {}
        }
        message
    }

    fn close(&mut self) -> impl Future<Output = Result<(), Self::Error>> + Send {
        self.inner.close()
    }
}
