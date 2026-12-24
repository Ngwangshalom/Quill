"""Writes every word and mark of Quill as a libFuzzer dictionary."""
import json, pathlib, re

root = pathlib.Path(__file__).resolve().parents[2]
words = set()
for page in (root / "book/src").glob("*.md"):
    for block in re.findall(r"```quill[^\n]*\n(.*?)```", page.read_text(), re.S):
        words.update(re.findall(r"[A-Za-z_]{2,20}", re.sub(r'"[^"\n]*"|--[^\n]*', "", block)))
marks = ["->", "..", "==", "!=", "<=", ">=", "--", "\n", "\n  ", "\n    ", "{", "}", "\"", "é", "😀"]
for word in sorted(words) + marks:
    print('"' + "".join(chr(b) if 32 < b < 127 and b not in (34, 92) else f"\\x{b:02x}" for b in word.encode()) + '"')
