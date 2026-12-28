"""Reads the parts of Java class files that say what a class is and what it uses."""
import struct
import zipfile


class ClassFile:
    """A class: its names, the methods it declares and what it refers to."""

    def __init__(self, data):
        self.data = data
        self.at = 8
        assert data[:4] == b"\xca\xfe\xba\xbe", "not a class file"
        self._constants()
        self.access = self._u2()
        self.name = self._class_name(self._u2())
        parent = self._u2()
        self.parent = self._class_name(parent) if parent else None
        self.interfaces = [self._class_name(self._u2()) for _ in range(self._u2())]
        for _ in range(self._u2()):
            self.at += 6
            self._attributes()
        # (name, descriptor) -> (access flags, bytecode or None)
        self.methods = {}
        for _ in range(self._u2()):
            access, name, descriptor = self._u2(), self._u2(), self._u2()
            code = self._attributes()
            self.methods[self.pool[name], self.pool[descriptor]] = (access, code)

    @property
    def is_interface(self):
        return bool(self.access & 0x0200)

    @property
    def is_abstract(self):
        return bool(self.access & 0x0400)

    def _u2(self):
        self.at += 2
        return struct.unpack_from(">H", self.data, self.at - 2)[0]

    def _constants(self):
        count = self._u2()
        self.pool = [None] * count
        i = 1
        while i < count:
            tag = self.data[self.at]
            self.at += 1
            if tag == 1:
                length = self._u2()
                raw = self.data[self.at : self.at + length]
                self.pool[i] = raw.decode("utf-8", "replace")
                self.at += length
            elif tag in (7, 8, 16, 19, 20):
                self.pool[i] = (tag, self._u2())
            elif tag in (9, 10, 11, 12, 17, 18):
                self.pool[i] = (tag, self._u2(), self._u2())
            elif tag == 15:
                self.at += 1
                self.pool[i] = (tag, self._u2())
            elif tag in (3, 4):
                self.at += 4
            elif tag in (5, 6):
                self.at += 8
                i += 1
            else:
                raise ValueError(f"unknown constant {tag}")
            i += 1

    def _class_name(self, index):
        return self.pool[self.pool[index][1]]

    def _attributes(self):
        """Skips attributes; returns the bytecode if one of them is `Code`."""
        code = None
        for _ in range(self._u2()):
            name = self.pool[self._u2()]
            (length,) = struct.unpack_from(">I", self.data, self.at)
            self.at += 4
            if name == "Code":
                (size,) = struct.unpack_from(">I", self.data, self.at + 4)
                code = self.data[self.at + 8 : self.at + 8 + size]
            self.at += length
        return code

    def classes(self):
        """The names of the classes it refers to."""
        return {self.pool[c[1]] for c in self.pool if isinstance(c, tuple) and c[0] == 7}

    def calls(self):
        """The methods it refers to, as (class, name, descriptor)."""
        found = set()
        for constant in self.pool:
            if isinstance(constant, tuple) and constant[0] in (10, 11):
                _, name, descriptor = self.pool[constant[2]]
                owner = self._class_name(constant[1])
                found.add((owner, self.pool[name], self.pool[descriptor]))
        return found


def read_jar(path):
    """The classes of a jar, and of the jars inside it."""
    with zipfile.ZipFile(path) as jar:
        yield from _read(jar)


def _read(jar):
    for name in jar.namelist():
        if name.endswith(".class") and not name.startswith("META-INF/versions/"):
            try:
                yield ClassFile(jar.read(name))
            except (AssertionError, IndexError, KeyError, TypeError, ValueError, struct.error):
                continue  # Obfuscated on purpose: nothing readable to learn from it.
        elif name.endswith(".jar"):
            with jar.open(name) as inner:
                try:
                    with zipfile.ZipFile(inner) as nested:
                        yield from _read(nested)
                except zipfile.BadZipFile:
                    continue
