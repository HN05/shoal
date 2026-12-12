import re

# A lifetime such as `'a` has no closing quote, so it matches no character
# literal.
RUST_TOKEN = re.compile(
    r"//[^\n]*|(?P<block>/\*)"
    r"|(?<!\w)[bc]?r(?P<hashes>#*)\"(?P<raw>.*?)\"(?P=hashes)"
    r"|(?<!\w)[bc]?\"(?P<text>(?:\\.|[^\"\\])*)\""
    r"|'(?:\\u\{[0-9a-fA-F_]+\}|\\x[0-9a-fA-F]{2}|\\.|[^'\\\n])'",
    re.DOTALL)
# A line continuation takes the whitespace that starts the next line with it.
RUST_ESCAPE = re.compile(r"\\(\n\s*|x[0-9a-fA-F]{2}|u\{[0-9a-fA-F_]+\}|.)", re.DOTALL)
CONTROL_ESCAPES = {"n": "\n", "r": "\r", "t": "\t", "0": "\0"}


def blank(text):
    """*text* with everything but its line breaks as spaces, so that offsets
    and line numbers stay."""
    return re.sub(r"[^\n]", " ", text)


def is_string(token):
    return token.group("raw") is not None or token.group("text") is not None


def code(source):
    """Rust *source* with its comments blanked and each string literal left
    as an empty `""` of the same length."""
    parts, at = [], 0
    while token := RUST_TOKEN.search(source, at):
        parts.append(source[at:token.start()])
        end = block_comment_end(source, token.end()) if token.group("block") else token.end()
        text = source[token.start():end]
        parts.append('"' + blank(text[1:-1]) + '"' if is_string(token) else blank(text))
        at = end
    parts.append(source[at:])
    return "".join(parts)


def block_comment_end(source, at):
    """The offset past the end of the block comment whose `/*` ends at *at*;
    Rust nests block comments."""
    depth = 1
    for mark in re.finditer(r"/\*|\*/", source[at:]):
        depth += 1 if mark.group(0) == "/*" else -1
        if depth == 0:
            return at + mark.end()
    return len(source)


def rust_literals(source):
    """(text, offsets) of each string literal in Rust *source*, outside
    comments: its text with each escape decoded, and the offset in *source*
    of each character of that text."""
    at = 0
    while token := RUST_TOKEN.search(source, at):
        at = token.end()
        if token.group("block"):
            at = block_comment_end(source, at)
        elif token.group("raw") is not None:
            start = token.start("raw")
            yield token.group("raw"), range(start, token.end("raw"))
        elif token.group("text") is not None:
            yield decoded(token.group("text"), token.start("text"))


def decoded(body, start):
    text, offsets, at = [], [], 0
    for escape in RUST_ESCAPE.finditer(body):
        text.append(body[at:escape.start()])
        offsets.extend(range(start + at, start + escape.start()))
        character = escaped(escape.group(1))
        text.append(character)
        offsets.extend([start + escape.start()] * len(character))
        at = escape.end()
    text.append(body[at:])
    offsets.extend(range(start + at, start + len(body)))
    return "".join(text), offsets


def escaped(code):
    """The text the Rust escape `\\{code}` stands for: one character, or
    none for a line continuation."""
    if code[0] == "\n":
        return ""
    if code[0] in "xu" and len(code) > 1:
        return chr(int(code.strip("xu{}").replace("_", ""), 16))
    return CONTROL_ESCAPES.get(code, code)
