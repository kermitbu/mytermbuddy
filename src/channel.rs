//! channel —— 每 pane 独立 channel 对（架构铁律第 5 条）
//!
//! 方向固定，容量硬上限 256（CODING_STANDARD 9.6.1）：
//! - PTY 输出 → Term：**丢旧**。用「有界丢旧队列」实现（std mpsc 的 SyncSender
//!   无 receiver 访问权做不到丢旧，无界通道又是红线）；读侧 push_back 满则
//!   pop_front，Term task 每 16ms tick 整体 `take` 排空，两端临界区都是 O(1)。
//! - 前端输入 → PTY stdin：**丢新**。tokio mpsc channel(256)，command 侧
//!   try_send 失败直接丢（用户输入必须保序，不能像输出那样乱序丢弃）。

use std::collections::VecDeque;
use std::sync::Mutex;

/// channel 容量硬上限（禁止无界通道）
pub const CHANNEL_CAP: usize = 256;

/// 有界丢旧队列：PTY 输出只关心最新内容，满了丢最旧
pub struct DropOldQueue {
    queue: Mutex<VecDeque<Vec<u8>>>,
    cap: usize,
}

impl DropOldQueue {
    pub fn new(cap: usize) -> Self {
        Self {
            queue: Mutex::new(VecDeque::with_capacity(cap)),
            cap,
        }
    }

    /// 入队：满则丢最旧一条再入队（语义上等价 mpsc 的丢旧策略）
    pub fn push(&self, data: Vec<u8>) {
        let mut guard = self.queue.lock().expect("drop-old queue poisoned");
        if guard.len() >= self.cap {
            guard.pop_front();
        }
        guard.push_back(data);
    }

    /// 整体排空（mem::take 零分配移交所有权），返回后队列为空
    pub fn drain(&self) -> VecDeque<Vec<u8>> {
        std::mem::take(&mut self.queue.lock().expect("drop-old queue poisoned"))
    }
}
