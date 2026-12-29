package dev.ferrite.api.internal;

import java.util.Queue;
import java.util.concurrent.Callable;
import java.util.concurrent.CancellationException;
import java.util.concurrent.ConcurrentLinkedQueue;
import java.util.concurrent.Future;
import java.util.concurrent.FutureTask;

/**
 * The one thread on which the Rust host calls Java: the thread that makes this object. What other
 * threads send here runs at the start of the next tick.
 */
public final class HostedMainThread implements FerriteMainThread {

    private final Thread thread = Thread.currentThread();
    private final Queue<FutureTask<?>> waiting = new ConcurrentLinkedQueue<>();
    private volatile boolean closed;

    @Override
    public boolean isPrimaryThread() {
        return Thread.currentThread() == this.thread;
    }

    @Override
    public <T> Future<T> submit(Callable<T> task) {
        FutureTask<T> future = new FutureTask<>(task);
        if (isPrimaryThread()) {
            future.run();
            return future;
        }
        this.waiting.add(future);
        if (this.closed) {
            future.cancel(false);
        }
        return future;
    }

    @Override
    public void execute(Runnable task) {
        if (isPrimaryThread()) {
            task.run();
        } else {
            submit(() -> {
                try {
                    task.run();
                } catch (RuntimeException | Error error) {
                    Thread.UncaughtExceptionHandler handler = this.thread.getUncaughtExceptionHandler();
                    handler.uncaughtException(this.thread, error);
                }
                return null;
            });
        }
    }

    @Override
    public void runWaiting() {
        // Only what waits now: a task that sends another one must not keep the tick from ending.
        for (int left = this.waiting.size(); left > 0; left--) {
            FutureTask<?> task = this.waiting.poll();
            if (task == null) {
                return;
            }
            task.run();
        }
    }

    /** Whoever still waits for an answer gets a {@link CancellationException}. */
    @Override
    public void shutdown() {
        this.closed = true;
        FutureTask<?> task;
        while ((task = this.waiting.poll()) != null) {
            task.cancel(false);
        }
    }
}
