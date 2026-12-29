"""Run with python3 tools/test_check_world_upgrade.py. No server jars required."""
from pathlib import Path
import sys
import tempfile
import unittest

from check_world_upgrade import coverage, run_console


class ConsoleTest(unittest.TestCase):
    def test_generated_slots_are_distinct_from_lost_source_chunks(self):
        with tempfile.TemporaryDirectory(dir=".") as folder:
            source, reference, output = [Path(folder) / v for v in ["old", "java", "new"]]
            for world, slots in [(source, [0, 1]), (reference, [0, 1, 32]), (output, [1])]:
                dim = "DIM-1" if world == source else "dimensions/minecraft/the_nether"
                region = world / dim / "region"
                region.mkdir(parents=True)
                header = bytearray(4096)
                for i in slots:
                    header[i*4+2] = 2
                (region / "r.-1.0.mca").write_bytes(header)
            result = coverage(source, reference, output)
            self.assertEqual(result["missing_source_slots"], [("minecraft/the_nether", -32, 0)])
            self.assertEqual(result["only_generated_by_oracle"], [("minecraft/the_nether", -32, 1)])

    def test_spawn_entities_can_load_after_blocks(self):
        delayed_server = """
print("ready")
assert input().startswith("forceload")
assert input().startswith("data get entity")
print("No entity was found")
assert input().startswith("data get entity")
print("Armor Stand has the following entity data")
assert input() == "data get block 1 70 1"
assert input() == "stop"
print("finished")
"""
        with tempfile.TemporaryDirectory(dir=".") as folder:
            log = run_console(Path(folder), [sys.executable, "-uc", delayed_server],
                              "ready", "data get block 1 70 1")
            self.assertIn("finished", log)


if __name__ == "__main__":
    unittest.main()
