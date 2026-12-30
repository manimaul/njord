#!/usr/bin/env python3
"""Adds the lowered digits the depth labels draw tenths and fathom-feet with.

A depth is one label ("5" and a smaller, lower "4" for 5.4 m), because MapLibre places and hides
separate labels separately and half a depth is a wrong depth. A style can shrink part of a label
but MapLibre Native cannot lower it, so the glyphs themselves are lowered: U+2080 to U+2089, which
Roboto's glyph files lack, become copies of the digits 0 to 9 moved down by DROP. They keep the
digits' full size, and the style's `font-scale` shrinks them (crates/njord-symbology, `soundg`).

Run it from anywhere after replacing the font files; it replaces glyphs it added before.
"""

from pathlib import Path

STACK = Path(__file__).resolve().parents[1] / "crates/njord-server/resources/www/fonts/Roboto Bold"
DROP = 12  # in the glyph files' 24 units per em, before the style's font-scale
SUBSCRIPT_ZERO = 0x2080


def read_varint(data, i):
    value = shift = 0
    while True:
        byte = data[i]
        i += 1
        value |= (byte & 127) << shift
        shift += 7
        if byte < 128:
            return value, i


def varint(value):
    out = bytearray()
    while value > 127:
        out.append(value & 127 | 128)
        value >>= 7
    out.append(value)
    return bytes(out)


def fields(data):
    """The (number, value) pairs of a protobuf message of varints and byte strings."""
    i, out = 0, []
    while i < len(data):
        key, i = read_varint(data, i)
        value, i = read_varint(data, i)
        if key & 7 == 2:
            value, i = data[i:i + value], i + value
        elif key & 7:
            raise ValueError(f"unexpected wire type {key & 7}")
        out.append((key >> 3, value))
    return out


def message(pairs):
    out = b""
    for number, value in pairs:
        if isinstance(value, int):
            out += varint(number << 3) + varint(value)
        else:
            out += varint(number << 3 | 2) + varint(len(value)) + value
    return out


def stack_of(path):
    (number, stack), = fields(path.read_bytes())
    assert number == 1
    return fields(stack)


def lowered(glyph, code):
    """The glyph (id = 1, bitmap = 2, width = 3, height = 4, left = 5, top = 6, advance = 7)."""
    def move(number, value):
        if number == 1:
            return code
        if number == 6:  # sint32, zigzag encoded
            top = ((value >> 1) ^ -(value & 1)) - DROP
            return top << 1 if top >= 0 else (-top << 1) - 1
        return value
    return message([(n, move(n, v)) for n, v in fields(glyph)])


def main():
    digits = {}
    for number, value in stack_of(STACK / "0-255.pbf"):
        if number == 3:
            code = dict(fields(value))[1]
            if ord("0") <= code <= ord("9"):
                digits[code - ord("0")] = value
    assert len(digits) == 10
    target = STACK / "8192-8447.pbf"
    head, glyphs = [], {}
    for number, value in stack_of(target):
        if number == 3:
            glyphs[dict(fields(value))[1]] = value
        else:
            head.append((number, value))
    for digit, glyph in digits.items():
        glyphs[SUBSCRIPT_ZERO + digit] = lowered(glyph, SUBSCRIPT_ZERO + digit)
    target.write_bytes(message([(1, message(head + [(3, glyphs[c]) for c in sorted(glyphs)]))]))


if __name__ == "__main__":
    main()
