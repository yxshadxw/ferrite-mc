package dev.ferrite.api;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

import dev.ferrite.api.internal.HostedMainThread;
import java.util.concurrent.CancellationException;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.Future;
import org.junit.jupiter.api.Test;

class HostedMainThreadTest {

    @Test
    void otherThreadsWaitForTheNextTick() throws Exception {
        HostedMainThread main = new HostedMainThread();
        assertTrue(main.isPrimaryThread());
        assertFalse(CompletableFuture.supplyAsync(main::isPrimaryThread).get());

        Future<Thread> where = CompletableFuture.supplyAsync(() -> main.submit(Thread::currentThread)).get();
        assertFalse(where.isDone());
        main.runWaiting();
        assertEquals(Thread.currentThread(), where.get());

        Future<Integer> late = CompletableFuture.supplyAsync(() -> main.submit(() -> 1)).get();
        main.shutdown();
        assertThrows(CancellationException.class, late::get);
        Future<Integer> later = CompletableFuture.supplyAsync(() -> main.submit(() -> 1)).get();
        assertThrows(CancellationException.class, later::get);
    }
}
