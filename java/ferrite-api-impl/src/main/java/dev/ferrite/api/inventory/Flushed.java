package dev.ferrite.api.inventory;

/** Something with items that plugins may change without a call of their own for it. */
public interface Flushed {

    /** Tells the server what plugins changed since the last time. */
    void flush();
}
