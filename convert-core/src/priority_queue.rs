//! Port of `src/PriorityQueue.ts`: a binary min-heap whose comparator returns a JS-style number.

/// A binary min-heap: [`PriorityQueue::poll`] returns the item the comparator ranks lowest.
///
/// The comparator returns a number like a JS comparator (negative, zero, positive, possibly NaN);
/// the sift operations mirror the source exactly, including how it breaks ties.
#[derive(Debug, Clone)]
pub struct PriorityQueue<T, F = fn(&T, &T) -> f64> {
    queue: Vec<T>,
    comparator: F,
}

impl<T, F: FnMut(&T, &T) -> f64> PriorityQueue<T, F> {
    /// `new PriorityQueue(comparator)`
    pub fn new(comparator: F) -> Self {
        Self {
            queue: Vec::new(),
            comparator,
        }
    }

    /// `add(item)`
    pub fn add(&mut self, item: T) {
        let queue = &mut self.queue;
        let mut k = queue.len();
        queue.push(item);
        while k > 0 {
            let parent = (k - 1) >> 1;
            if (self.comparator)(&queue[k], &queue[parent]) >= 0.0 {
                break;
            }
            queue.swap(k, parent);
            k = parent;
        }
    }

    /// `poll()`: removes and returns the lowest-ranked item, or `None` if empty.
    pub fn poll(&mut self) -> Option<T> {
        let queue = &mut self.queue;
        if queue.len() <= 1 {
            return queue.pop();
        }
        // The last item is sifted down from the root; the old root is returned.
        let item = queue.pop()?;
        let result = std::mem::replace(&mut queue[0], item);
        let size = queue.len();
        let mut k = 0;
        loop {
            let mut child = 2 * k + 1;
            if child >= size {
                break;
            }
            if child + 1 < size && (self.comparator)(&queue[child + 1], &queue[child]) < 0.0 {
                child += 1;
            }
            if (self.comparator)(&queue[k], &queue[child]) <= 0.0 {
                break;
            }
            queue.swap(k, child);
            k = child;
        }
        Some(result)
    }

    /// `peek()`
    pub fn peek(&self) -> Option<&T> {
        self.queue.first()
    }

    /// `clear()`
    pub fn clear(&mut self) {
        self.queue.clear();
    }

    /// `size()`
    pub fn size(&self) -> usize {
        self.queue.len()
    }

    /// `empty()`
    pub fn empty(&self) -> bool {
        self.queue.is_empty()
    }
}
