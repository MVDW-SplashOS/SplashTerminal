#!/usr/bin/env python3
"""The program itself, with real keys and a real mouse, on a display of its own.

    tests/input.py [path to splash-terminal]

Needs Xvfb, setxkbmap, libXtst and, for SPLASH_SHOTS=<dir>, ImageMagick.
"""

import ctypes
import os
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import time

PROGRAM = os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else "target/debug/splash-terminal")
HOME = tempfile.mkdtemp(prefix="splash-terminal-input-")
# (sh is another shell on every system)
SH = os.environ.get("SPLASH_SHELL", "/bin/sh")
# the middle of the tab bar, under the header
BAR = 66
SHOTS = os.environ.get("SPLASH_SHOTS")
X = ctypes.CDLL("libX11.so.6")
T = ctypes.CDLL("libXtst.so.6")
X.XOpenDisplay.restype = ctypes.c_void_p
X.XOpenDisplay.argtypes = [ctypes.c_char_p]
X.XStringToKeysym.restype = ctypes.c_ulong
X.XDefaultRootWindow.restype = ctypes.c_ulong
NAMES = {" ": "space", "\n": "Return", "'": "apostrophe", ">": "greater", "/": "slash", "-": "minus", ";": "semicolon", "\\": "backslash", "[": "bracketleft", "?": "question", ".": "period", '"': "quotedbl", "$": "dollar", "=": "equal", "|": "bar", "~": "asciitilde", ":": "colon"}
SHIFTED = set('>?"$|~:') | set("ABCDEFGHIJKLMNOPQRSTUVWXYZ")


class Screen:
    def __init__(self):
        read, write = os.pipe()
        self.x = subprocess.Popen(["Xvfb", "-displayfd", str(write), "-screen", "0", "1000x700x24", "-nolisten", "tcp"], pass_fds=[write], stderr=subprocess.DEVNULL)
        os.close(write)
        self.name = ":" + os.read(read, 16).decode().strip()
        self.d = ctypes.c_void_p(X.XOpenDisplay(self.name.encode()))
        self.env = {k: v for k, v in os.environ.items() if k not in ("WAYLAND_DISPLAY", "XAUTHORITY", "ENV")}
        self.env.update(DISPLAY=self.name, GDK_BACKEND="x11", DBUS_SESSION_BUS_ADDRESS="disabled:", GSETTINGS_BACKEND="memory", HOME=HOME, XDG_CONFIG_HOME=HOME + "/config", XDG_DATA_HOME=HOME + "/data", XDG_STATE_HOME=HOME + "/state", XDG_CACHE_HOME=HOME + "/cache", SHELL=SH, PS1="$ ", GTK_IM_MODULE="gtk-im-context-simple")
        self.layout("us")

    def layout(self, *args):
        subprocess.run(["setxkbmap", *args], env=self.env, check=True)
        time.sleep(0.2)

    def code(self, name):
        sym = X.XStringToKeysym(name.encode())
        return X.XKeysymToKeycode(self.d, ctypes.c_ulong(sym))

    def key(self, name, *mods):
        codes = [self.code(m) for m in mods] + [self.code(name)]
        assert all(codes), (name, mods)
        for c in codes:
            T.XTestFakeKeyEvent(self.d, c, 1, 0)
        for c in reversed(codes):
            T.XTestFakeKeyEvent(self.d, c, 0, 0)
        X.XSync(self.d, 0)
        time.sleep(0.012)

    def type(self, text):
        for c in text:
            self.key(NAMES.get(c, c), *(["Shift_L"] if c in SHIFTED else []))

    def move(self, x, y):
        T.XTestFakeMotionEvent(self.d, -1, int(x), int(y), 0)
        X.XSync(self.d, 0)
        time.sleep(0.05)

    def button(self, n, down):
        T.XTestFakeButtonEvent(self.d, n, int(down), 0)
        X.XSync(self.d, 0)
        time.sleep(0.03)

    def click(self, x, y, n=1, times=1):
        self.move(x, y)
        for _ in range(times):
            self.button(n, True)
            self.button(n, False)

    def shot(self, name):
        if SHOTS:
            time.sleep(0.4)
            subprocess.run(["import", "-window", "root", os.path.join(SHOTS, name + ".png")], env=self.env, check=True)


def until(what, f, seconds=10):
    end = time.time() + seconds
    while time.time() < end:
        try:
            v = f()
        except (OSError, ValueError):
            v = None
        if v:
            return v
        time.sleep(0.03)
    raise SystemExit(f"waited in vain: {what}")


def read(name):
    with open(os.path.join(HOME, name), "rb") as f:
        return f.read()


def equal(a, b):
    assert a == b, f"{a!r} is not {b!r}"


def main():
    s = Screen()
    with open(HOME + "/inputrc", "w") as f:
        f.write("set enable-bracketed-paste off\n")
    s.env["INPUTRC"] = HOME + "/inputrc"
    os.makedirs(HOME + "/config/splashos/settings")
    with open(HOME + "/config/splashos/settings/com.splashos.Terminal.json", "w") as f:
        f.write('{"font": "DejaVu Sans Mono 11", "bell": false}')
    # where a link goes, and a browser for it
    os.makedirs(HOME + "/data/applications")
    with open(HOME + "/browser", "w") as f:
        f.write(f'#!/bin/sh\necho "$1" > {HOME}/opened\n')
    os.chmod(HOME + "/browser", 0o755)
    with open(HOME + "/data/applications/browser.desktop", "w") as f:
        f.write(f"[Desktop Entry]\nType=Application\nName=Browser\nExec={HOME}/browser %u\nMimeType=x-scheme-handler/https;\n")
    with open(HOME + "/config/mimeapps.list", "w") as f:
        f.write("[Default Applications]\nx-scheme-handler/https=browser.desktop\n")
    equal(subprocess.run([PROGRAM, "--version"], env=s.env, capture_output=True, text=True).stdout.split()[0], "splash-terminal")
    equal(subprocess.run([PROGRAM, "--nonsense"], env=s.env, capture_output=True).returncode, 2)
    log = open(HOME + "/log", "w+")
    with open(HOME + "/start", "w") as f:
        f.write(f'echo "$@" > args\nexec {SH}\n')
    # no option at all behind the --: GApplication takes the -- away then
    p = subprocess.Popen([PROGRAM, "--", SH, "start", "it"], env=s.env, cwd=HOME, stderr=log)
    try:
        until("the shell", lambda: read("args"))
        equal(read("args"), b"it\n")
        time.sleep(1.0)
        run(s)
        dragging(s)
        s.key("w", "Control_L", "Shift_L")
        until("it ends with its last tab", lambda: p.poll() is not None)
        log.seek(0)
        said = [l for l in log.read().splitlines() if re.search("CRITICAL|WARNING", l) and not re.search("portal|accessib|a11y|dconf|session bus|Vulkan|EGL|gdk_frame_timings_submitted", l)]
        equal(said, [])
        equal(p.returncode, 0)
        print("input: all passed")
    except (SystemExit, AssertionError):
        s.shot("input-failed")
        log.seek(0)
        print(log.read()[-3000:], file=sys.stderr)
        raise
    finally:
        p.kill()
        s.x.terminate()
        shutil.rmtree(HOME, ignore_errors=True)


def run(s):
    # keys, with Shift; the window has the focus without asking for it
    s.type("echo 'Hello; World'> a\n")
    until("typing", lambda: read("a") == b"Hello; World\n")
    # a dead key, and a letter that the layout makes with AltGr
    s.layout("us", "intl")
    s.type("cat > b\n")
    time.sleep(0.2)
    s.key("dead_acute")
    s.key("e")
    s.key("s", "ISO_Level3_Shift")
    s.type("\n")
    s.key("d", "Control_L")
    until("é and ß", lambda: read("b") == "éß\n".encode())
    # Ctrl+C goes by the letter, not by its place
    s.layout("fr")
    s.key("a")
    s.key("c", "Control_L")
    s.layout("us")
    time.sleep(0.2)
    # what the keys send
    s.type("printf '\\033[?1h'; stty raw -echo; head -c 14 > c; stty sane; clear\n")
    time.sleep(0.4)
    s.key("Up")
    s.key("F5")
    s.key("Tab", "Shift_L")
    s.key("b", "Alt_L")
    s.key("Escape")
    until("codes", lambda: len(read("c")) == 14)
    equal(read("c"), b"\x1bOA\x1b[15~\x1b[Z\x1bb\x1b"[:14])
    time.sleep(0.3)
    # the first line of the window, under the header
    s.type("clear; echo select these https://a.example/x\n")
    time.sleep(0.4)
    s.shot("input")
    x, y, cw, ch = place(s)
    # a word with two clicks; the middle button puts it in the program
    s.click(x + 9 * cw, y, times=2)
    s.type("cat > d\n")
    time.sleep(0.2)
    s.click(x + 30 * cw, y + 10 * ch, 2)
    time.sleep(0.3)
    s.type("\n")
    s.key("d", "Control_L")
    until("the selection", lambda: read("d") == b"these\n")
    # dragging, and Ctrl+Shift+C and V
    s.move(x - 0.3 * cw, y)
    s.button(1, True)
    s.move(x + 3 * cw, y)
    s.move(x + 5.3 * cw, y)
    s.button(1, False)
    s.shot("selection")
    s.key("c", "Control_L", "Shift_L")
    s.type("cat > e\n")
    time.sleep(0.2)
    s.key("v", "Control_L", "Shift_L")
    time.sleep(0.3)
    s.type("\n")
    s.key("d", "Control_L")
    until("copy and paste", lambda: read("e") == b"select\n")
    # a link: Ctrl and a click
    s.move(x + 20 * cw, y)
    T.XTestFakeKeyEvent(s.d, s.code("Control_L"), 1, 0)
    s.click(x + 21 * cw, y)
    T.XTestFakeKeyEvent(s.d, s.code("Control_L"), 0, 0)
    X.XSync(s.d, 0)
    until("the browser", lambda: read("opened") == b"https://a.example/x\n")
    # the menu of a link
    s.click(x + 22 * cw, y, 3)
    s.shot("context-menu")
    s.key("Escape")
    time.sleep(0.4)
    # a program that takes the mouse
    s.type("printf '\\033[?1000h\\033[?1006h'; stty raw -echo; head -c 18 > f; stty sane; printf '\\033[?1000l'; clear\n")
    time.sleep(0.4)
    s.click(x + 2 * cw, y + 2 * ch)
    until("the mouse", lambda: len(read("f")) == 18)
    m = re.fullmatch(rb"\x1b\[<0;3;3M\x1b\[<0;3;3m", read("f"))
    assert m, read("f")
    time.sleep(0.3)
    # a full-screen program that does not: the wheel is arrow keys
    s.type("printf '\\033[?1l\\033[?1049h'; stty raw -echo; head -c 9 > g; stty sane; printf '\\033[?1049l'; clear\n")
    time.sleep(0.4)
    s.click(x + 5 * cw, y + 3 * ch, 5)
    until("the wheel", lambda: read("g") == b"\x1b[B" * 3)
    time.sleep(0.3)
    # the main menu
    s.key("F10")
    s.shot("main-menu")
    s.key("Escape")
    time.sleep(0.4)


def dragging(s):
    """A tab goes to another place with the program in it, however long it takes."""
    # (no Shift here: XTest does not have it on Xwayland 26)
    with open(HOME + "/listen", "w") as f:
        f.write(f"cd {HOME}; echo $$ > pid; while read l; do echo $l > heard; done\n")

    def listener():
        if os.path.exists(HOME + "/pid"):
            os.remove(HOME + "/pid")
        # the button for a new tab
        s.click(28, 28)
        time.sleep(0.8)
        s.type("exec sh listen\n")
        return int(until("the program of the tab", lambda: read("pid")))

    def drag(name, start, end, meanwhile=lambda: None):
        s.click(start, BAR)
        time.sleep(0.6)
        s.button(1, True)
        for i in range(13):
            s.move(start, BAR + 12 * i)
        # away from the bar it is in no window at all
        time.sleep(0.6)
        meanwhile()
        s.shot("dragging-" + name)
        for i in range(1, 11):
            s.move(start + (end[0] - start) * i / 10, BAR + 144 + (end[1] - BAR - 144) * i / 10)
        time.sleep(0.3)
        s.button(1, False)
        time.sleep(0.8)
        s.move(400, 300)
        s.shot("dragged-" + name)

    pid = listener()
    # (not to a window of its own: X needs a window manager for a drop on nothing)
    drag("back", 600, (150, BAR))
    assert os.path.exists(f"/proc/{pid}"), "dragging stopped the program"
    s.type("back\n")
    until("the program after dragging", lambda: read("heard") == b"back\n")
    os.kill(pid, signal.SIGKILL)
    time.sleep(0.6)
    # a program that ends on the way: its tab goes as soon as it is dropped
    pid = listener()
    drag("ended", 600, (150, BAR), lambda: os.kill(pid, signal.SIGKILL))


def place(s):
    """Where the first line is, and the size of a cell: asked from the program."""
    s.type("printf '\\033[16t'; stty raw -echo; dd bs=20 count=1 of=cell 2> x; stty sane\n")
    m = until("the size of a cell", lambda: re.search(rb"6;(\d+);(\d+)t", read("cell")))
    h, w = int(m[1]), int(m[2])
    # the pixel of a click tells where the text begins
    s.type("printf '\\033[?1000h\\033[?1016h'; stty raw -echo; dd bs=30 count=1 of=at 2> x; stty sane; printf '\\033[?1016l\\033[?1000l'\n")
    time.sleep(0.4)
    s.click(400, 300)
    m = until("a click", lambda: re.search(rb"<0;(\d+);(\d+)M", read("at")))
    x, y = 400 - int(m[1]), 300 - int(m[2])
    time.sleep(0.3)
    s.type("clear; echo select these https://a.example/x\n")
    time.sleep(0.4)
    return x + w / 2, y + h / 2, w, h


if __name__ == "__main__":
    main()
