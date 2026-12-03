type Write = () => Promise<unknown>;
interface FileWrites {
  next: Write | undefined;
  done: Promise<void>;
}

const writes = new Map<string, FileWrites>();

export function pendingModalWrite(fileKey: string): Promise<void> | undefined {
  return writes.get(fileKey)?.done;
}

// A reopened modal joins the same queue. Only the most recent waiting save
// needs to reach disk, and an edit without a save request never enters it.
export function queueModalWrite(fileKey: string, write: Write): Promise<void> {
  const current = writes.get(fileKey);
  if (current) {
    current.next = write;
    return current.done;
  }
  const queue: FileWrites = { next: write, done: Promise.resolve() };
  writes.set(fileKey, queue);
  queue.done = Promise.resolve().then(async () => {
    try {
      while (queue.next) {
        const next = queue.next;
        queue.next = undefined;
        try {
          await next();
        } catch (error) {
          if (!queue.next) throw error;
        }
      }
    } finally {
      writes.delete(fileKey);
    }
  });
  return queue.done;
}
