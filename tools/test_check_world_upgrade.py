"""Run with python3 tools/test_check_world_upgrade.py. No server jars required."""
from pathlib import Path
import sys
import tempfile
import unittest

from check_world_upgrade import run_console


class ConsoleTest(unittest.TestCase):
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
