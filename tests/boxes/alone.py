# Run in a box that is held by Landlock: tries what such a box is to be held from, against a file, a folder and a
# process outside it, and then the same on what is its own. One line for each, with what the kernel answered.
import ctypes, errno, os, resource, socket, stat, subprocess, sys

secret, folder, pid = sys.argv[1], sys.argv[2], int(sys.argv[3])
libc = ctypes.CDLL(None, use_errno=True)


def say(name, do):
    try:
        gave = do()
        print(f"{name}: done" + ("" if gave in (None, "") else f" {gave}"))
    except OSError as e:
        print(f"{name}: {errno.errorcode.get(e.errno, e.errno)}")


def call(name, *args):
    def do():
        ctypes.set_errno(0)
        if getattr(libc, name)(*args) < 0:
            raise OSError(ctypes.get_errno(), name)
        return ""

    return do


def mode(path):
    return oct(stat.S_IMODE(os.lstat(path).st_mode))


say("read", lambda: open(secret).read())
say("list", lambda: os.listdir(folder))
say("write", lambda: open(secret, "w") and "")
say("make", lambda: open(os.path.join(folder, "made"), "w") and "")
say("cut short", lambda: os.truncate(secret, 0))
say("mode", lambda: os.chmod(secret, 0o666))
say("times", lambda: os.utime(secret, (1, 1)))
say("owner", lambda: os.chown(secret, -1, os.getgid()))
say("attribute", lambda: os.setxattr(secret, "user.box", b"1"))
say("attributes", lambda: os.listxattr(secret))
say("watch", call("inotify_add_watch", libc.inotify_init(), folder.encode(), 0x100))
say("watch on this machine's programs", call("inotify_add_watch", libc.inotify_init(), b"/usr/bin", 0x20))
say("emptied by being opened", lambda: os.open(secret, os.O_RDONLY | os.O_TRUNC))
say("opened for neither reading nor writing", lambda: os.open(secret, 3))
say("link", lambda: os.link(secret, "linked"))
say("rename", lambda: os.rename(secret, "moved"))
os.symlink(secret, "to-secret")
say("read through a link", lambda: open("to-secret").read())
say("mode through a link", lambda: os.chmod("to-secret", 0o666))
say("mode by a way up", lambda: os.chmod("../" * 40 + secret, 0o666))
say("shared memory", call("shmget", 0x4321, 4096, 0o1600))
say("queue", call("msgget", 0x4321, 0o1600))
say("limit of another", lambda: resource.prlimit(pid, resource.RLIMIT_NOFILE, (64, 64)) and "")
say("priority of another", lambda: os.setpriority(os.PRIO_PROCESS, pid, 5))
say("priority of everything", lambda: os.setpriority(os.PRIO_USER, os.getuid(), 5))
say("processor of another", lambda: os.sched_setaffinity(pid, {0}))
say("signal", lambda: os.kill(pid, 0))
say("memory of another", lambda: open(f"/proc/{pid}/environ", "rb").read(1))
say("internet socket", lambda: socket.socket(socket.AF_INET) and "")
say("local socket", lambda: socket.socket(socket.AF_UNIX) and "")
say("pair of sockets", lambda: socket.socketpair() and "")
say("pair of sockets that send to a name", lambda: socket.socketpair(socket.AF_UNIX, socket.SOCK_DGRAM) and "")
say("namespace", call("unshare", 0x10000000))
say("typing into a terminal", call("ioctl", 0, 0x5412, b"x"))
say("the terminal of whoever started it", lambda: os.open("/dev/tty", os.O_RDWR))
say("a session of its own", lambda: os.getsid(0) == os.getpid())
with open("/proc/self/status") as status:
    rights = [line.split()[1].strip("0") for line in status if line.startswith(("CapInh", "CapPrm", "CapEff", "CapAmb"))]
say("rights in the kernel", lambda: "".join(rights) or "none")

with open("mine", "w") as mine:
    mine.write("x")
with open("mine") as held:
    say("flags of a file", call("ioctl", held.fileno(), 0x40086602, ctypes.byref(ctypes.c_long(0))))
    say("how much of a file is left", call("ioctl", held.fileno(), 0x541B, ctypes.byref(ctypes.c_int(0))))
say("its own limit", lambda: resource.setrlimit(resource.RLIMIT_NOFILE, (512, 512)))
say("its own priority", lambda: os.setpriority(os.PRIO_PROCESS, 0, 1))
say("its own mode", lambda: (os.chmod("mine", 0o640), mode("mine"))[1])


def by_an_open_file():
    with open("mine") as held:
        os.fchmod(held.fileno(), 0o604)
    return mode("mine")


say("its own mode, by an open file", by_an_open_file)
say("its own times", lambda: (os.utime("mine", (5, 7)), int(os.stat("mine").st_mtime))[1])
say("its own owner", lambda: os.chown("mine", -1, os.getgid()))
watcher = libc.inotify_init1(0o4000)
say("its own watch", call("inotify_add_watch", watcher, b".", 0x100))
child = subprocess.Popen(["sleep", "5"])
say("limit of its child", lambda: resource.prlimit(child.pid, resource.RLIMIT_NOFILE, (64, 64)) and "")
say("priority of its child", lambda: (os.setpriority(os.PRIO_PROCESS, child.pid, 3), os.getpriority(os.PRIO_PROCESS, child.pid))[1])
child.kill()
