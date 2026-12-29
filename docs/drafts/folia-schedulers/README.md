# Unfinished: plugin tasks on region threads

**Nothing here has been compiled or run.** It is a draft of Folia's region, entity, global and
async schedulers for plugins, kept so the work is not lost. It is not part of the server.

- `apply.py` puts the files in place and edits the sources; run it from the root of the
  repository. Each edit names the exact text it replaces and stops if that text is not there.
  It does not undo the edits it made before it stopped, so commit first.
- `plugin_regions.rs`, `regions.rs`: running due tasks on the region that owns a chunk.
- `Regions.java`, `Place.java`: the same on the Java side.
- `RegionChecks.java`, `test.rs`: a fixture for the world plugin and two tests on a real server
  (tasks run on the region of their chunk; they go on while regions merge and split).
- `RegionThreadsTest.java`: unit tests of events and tasks with threads that stand in for regions.

The idea: the thread of the plugins never waits for a region, while a region may wait for the
thread of the plugins. That is what should make deadlocks impossible; it still has to be shown
with a test. Plugins without `folia-supported` keep their one thread.

Problems of the present schedulers that the draft also fixes:

- The async pool has only two threads.
- `runTask(plugin, Consumer)` runs its body at once instead of as a task.
- The queue of synchronous tasks is not safe to use from several threads.
