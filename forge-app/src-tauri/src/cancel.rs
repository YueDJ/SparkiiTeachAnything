//! 请求取消令牌：切换方向 / 关窗 / 新请求 / 取消按钮都通过它中止在途 HTTP。

use std::sync::Arc;
use tokio::sync::watch;

#[derive(Clone)]
pub struct CancelToken {
    inner: Arc<watch::Sender<bool>>,
}

impl CancelToken {
    pub fn new() -> Self {
        let (tx, _rx) = watch::channel(false);
        CancelToken {
            inner: Arc::new(tx),
        }
    }
    pub fn cancel(&self) {
        self.inner.send_replace(true);
    }
    pub fn is_cancelled(&self) -> bool {
        *self.inner.borrow()
    }
    pub fn same(&self, other: &CancelToken) -> bool {
        Arc::ptr_eq(&self.inner, &other.inner)
    }
    pub async fn cancelled(&self) {
        let mut rx = self.inner.subscribe();
        if *rx.borrow() {
            return;
        }
        let _ = rx.wait_for(|v| *v).await;
    }
}

impl Default for CancelToken {
    fn default() -> Self {
        Self::new()
    }
}
