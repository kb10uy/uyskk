from pathlib import Path

PLANE2_ROWS = {1, 3, 4, 5, 8, 12, 13, 14, 15, *range(78, 95)}


def cell(prefix, row, column):
    if prefix and row not in PLANE2_ROWS:
        return 0
    try:
        text = (prefix + bytes([0xA0 + row, 0xA0 + column])).decode("euc_jis_2004")
    except UnicodeDecodeError:
        return 0
    first = ord(text[0])
    second = ord(text[1]) if len(text) == 2 else 0
    assert len(text) <= 2 and first < 1 << 18 and second < 1 << 14
    return first | second << 18


def plane(name, prefix):
    rows = (", ".join(f"{cell(prefix, row, column):#x}" for column in range(1, 95)) for row in range(1, 95))
    body = "".join(f"    {row},\n" for row in rows)
    return f"#[rustfmt::skip]\npub static {name}: [u32; 8836] = [\n{body}];\n"


source = plane("PLANE1", b"") + "\n" + plane("PLANE2", b"\x8f")
(Path(__file__).parent.parent / "src" / "decode" / "jisx0213.rs").write_bytes(source.encode())
