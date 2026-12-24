"""Collects the programs Quill already has, as the place where fuzzing starts."""
import hashlib, pathlib, re, sys

root = pathlib.Path(__file__).resolve().parents[2]
out = pathlib.Path(sys.argv[1])


def save(target, text):
    folder = out / target
    folder.mkdir(parents=True, exist_ok=True)
    data = text.encode()
    if 0 < len(data) <= 4096:
        (folder / hashlib.sha1(data).hexdigest()).write_bytes(data)


for page in (root / "book/src").glob("*.md"):
    for block in re.findall(r"```quill[^\n]*\n(.*?)```", page.read_text(), re.S):
        save("program", block)
for folder in ("examples", "templates"):
    for file in (root / folder).rglob("*.quill"):
        save("program", file.read_text())
# The programs inside the Rust tests are written as "..." with \n in them.
for file in (root / "src").glob("*.rs"):
    for text in re.findall(r'"((?:[^"\\]|\\.)*)"', file.read_text()):
        if "\\n" in text or text.startswith(("say ", "check ")):
            text = re.sub(r"\\\n\s*", "", text)
            for written, meant in (("\\n", "\n"), ('\\"', '"'), ("\\t", "\t"), ("\\\\", "\\")):
                text = text.replace(written, meant)
            save("program", text)

order = '{"name":"Amina","guests":2,"fee":"500.00","day":"2026-12-04","at":"2026-12-04T18:30:00+04:00","ok":true,"state":"Open","notes":["a","\\u00e9"]}'
for text in ["1", "-0.10", "1e5", '"2.5"', "null", '"Open"', "Open", "2026-12-04", '"2026-12-04T18:30:00Z"',
             '"2026-12-04T18:30:00+04:00[Asia/Dubai]"', "[1,2.50,3]", order, f"[{order}]", "true", '"text"']:
    save("json", text)
for text in ["+1.5,-2.25,2", " 100,/3,4", " 0.0001,!99999999999999999999,9", " 12345678901234567890.12345,+7.0,1"]:
    save("numbers", text)
for text in ["GET\n/hello/Amina%20K\n\n", "GET\n/items/a/b?page=2&x=%41+b\n\n", "GET\n/me\nsession=\"abc\"; a=b\n",
             'POST\n/orders\n\n{"item": "Pen", "quantity": 3, "price": "2.50"}', "PUT\n/\n\n",
             "POST\n/paid\nt=1796378400,v1=0ea53517d825a3927d1f6d91b9a4983f393784fdacc06fe780da2e35dd7293e9\n{}", "POST\n/paid\nsha256=757107ea\n{}"]:
    save("web", text)
