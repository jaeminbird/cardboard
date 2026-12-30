"""Sits at a terminal in a box as a person does: terminal.py CARDBOARD BOX, with a shell as the command that runs in it."""

import fcntl, os, pty, re, select, signal, struct, subprocess, sys, termios, time

program, box = sys.argv[1:3]
pid, screen = pty.fork()
if pid == 0:
    os.environ["TERM"] = "xterm"
    # A test that was started behind a shell has Ctrl-C ignored, and so would whatever it starts.
    for sent in (signal.SIGINT, signal.SIGQUIT, signal.SIGTSTP):
        signal.signal(sent, signal.SIG_DFL)
    os.execv(program, [program, "exec", box, "--", "bash", "--norc", "-i"])


def size(lines, columns):
    fcntl.ioctl(screen, termios.TIOCSWINSZ, struct.pack("HHHH", lines, columns, 0, 0))


def how_it_stands():
    """The size of the window out here, what each process below this one waits for, and what the shell says after Ctrl-C."""
    ours = struct.unpack("HHHH", fcntl.ioctl(screen, termios.TIOCGWINSZ, bytes(8)))[:2]
    all = subprocess.run(["ps", "-eo", "pid,ppid,pgid,tpgid,stat,wchan:24,args"], capture_output=True, text=True).stdout
    below, tree = {str(pid)}, []
    for line in sorted(all.splitlines()[1:], key=lambda line: int(line.split()[0])):
        if line.split()[0] in below or line.split()[1] in below:
            below.add(line.split()[0])
            tree.append(line[:150])
    types("\x03stty size; jobs\n")
    said, end = "", time.time() + 3
    while select.select([screen], [], [], max(0, end - time.time()))[0]:
        said += os.read(screen, 65536).decode(errors="replace")
    return "\n".join([f"the window is {ours}", *tree, f"after Ctrl-C: {said!r}"])


def until(*words):
    said, end = "", time.time() + 20
    while not any(word in said for word in words):
        if time.time() > end or not select.select([screen], [], [], end - time.time())[0]:
            sys.exit(f"waited for {words} and saw {said!r}\n{how_it_stands()}")
        said += re.sub(r"\x1b\[[0-9;?]*[a-zA-Z]|\x1b[=>]|\r", "", os.read(screen, 65536).decode(errors="replace"))
    return said


def types(text):
    os.write(screen, text.encode())


count = 0


def runs(line, keys=""):
    """What a line prints. The word that ends it is written so that the line as it is typed does not have it."""
    global count
    count += 1
    types(f"{line}; echo e''nd-{count}\n{keys}")
    return until(f"end-{count}\n")


def expects(what, said, *words):
    if not all(word in said for word in words):
        sys.exit(f"{what}: {said!r}")


def sleeps():
    """Starts what sleeps, and waits until that itself says so: a key that is typed before would go to the shell."""
    types("""sh -c 'echo sl""eeps; exec sleep 100'\n""")
    until("sleeps\n")


size(24, 80)
types("PS1='> '; echo rea''dy\n")
until("ready\n")
expects("the terminal has a name", runs("tty"), "\n/dev/")
expects("its size", runs("stty size"), "\n24 80\n")
size(40, 120)
types("while [ \"$(stty size)\" != '40 120' ]; do sleep 0.05; done; echo gr''own\n")
until("grown\n")

sleeps()
types("\x03")
expects("Ctrl-C ends the command and not the shell", runs("echo code $?"), "\ncode 130\n")

sleeps()
types("\x1a")
until("Stopped")
expects("a stopped command goes on behind", runs("bg; sleep 0.1; jobs"), "Running")
types("fg\n")
until("sleep 100'\n")
time.sleep(0.3)
types("\x03")
expects("and is brought back", runs("echo code $?"), "\ncode 130\n")

types("""sh -c 'echo ta""kes; exec cat > typed'; echo wr''itten\n""")
until("takes\n")
types("a line\n\x04")
until("written\n")
expects("Ctrl-D ends what is typed", runs("cat typed"), "\na line\n")

types("stty -echo; echo wo''rd; read word; stty echo; echo has ${#word} let''ters\n")
until("word\n")
types("secret\n")
said = until("letters\n")
if "secret" in said:
    sys.exit(f"a word that is not to be shown was shown: {said!r}")
expects("a word that is not shown is read", said, "has 6 letters")

types("exit 7\n")
ended = os.waitstatus_to_exitcode(os.waitpid(pid, 0)[1])
if ended != 7:
    sys.exit(f"the shell ended with 7, and cardboard with {ended}")
print("all as at any terminal")
