# An agent in a box

A box is made to be the place an agent itself runs. The agent, the tools it starts and the servers it talks to
are then all in the box and behind [the gate](gate.md), and none of them runs on your machine outside it.

```console
$ cardboard make fix --image node:24 --of ~/code/app --same-path
$ cardboard in fix --allow api.example.com -- agent "Fix the failing test"
```

## The folder at its own path

`cardboard make NAME --of DIR --same-path` shows the folder at the path it has on your machine, in place of
`/work`, and commands start there.

- **Why.** An editor that starts an agent sends it paths as the editor knows them. An agent writes paths into its
  own records, and a compiler into its messages. With the folder at the same path in the box, each of those means
  the same file on both sides.
- **What the box writes still never reaches the folder.** It is the same layer of the box's own, shown at another
  place. Marks, forks and going back work as they do at `/work`, and a fork shows the folder at the same path.
- **The rest of your machine is not there.** The home folder in a box is `/home/user`, whatever yours is, and it
  is the box's own.
- **Where it can't be.** A box has a system of its own, so a folder is not shown at `/`, `/home`, `/home/user`
  or `/tmp`, nor at or in `/usr`, `/etc`, `/run`, `/proc`, `/dev`, `/sys`, `/bin`, `/sbin`, `/lib` or `/lib64`.
  A folder that lies in `/tmp` or in `/home/user` is shown, with the box's own `/tmp` or home folder around it.
  `--tool DIR` can't name a folder that holds the work or lies in it.

## A program that speaks over standard input and output

An editor starts an agent, and an agent starts an MCP server, as a program whose standard input and output carry
a protocol. In a box that is the same command line with a few words in front:

```json
{ "command": "cardboard", "args": ["in", "fix", "--", "the-server", "--stdio"] }
```

- **Standard input and output are the command's alone.** cardboard reads nothing from the one and writes nothing
  to the other. Bytes go through as they are.
- **What cardboard has to say goes to standard error,** when the command has ended: a limit that was gone over,
  hosts that were asked for and refused, which values were put into how many requests.
- **It ends as the command ends:** with its exit code, or with 128 and the number of the signal that ended it.
- **When its input is closed, the command sees the end of it** and can finish as it would anywhere.
- **A stop is passed on to the command first.** `kill`, a terminal that goes away, and Ctrl-C where cardboard is
  not on a terminal reach cardboard as a signal, and the command is sent the same one. It then has ten seconds to
  write down what it has to and end by itself, which is what a container has under `docker stop`. After that, or
  at a second stop, everything in the box is ended.
- **A command that joined is passed the stop that its own `cardboard in` was sent,** and the box's first command
  runs on. A second stop ends the one that joined.
- **A terminal of its own, when there is one.** If cardboard's input and output are both a terminal, the command
  gets a terminal of the box's own. If either is a pipe or a file, it gets them as they are.
- **A second command joins.** While the agent runs, `cardboard in fix -- COMMAND` runs beside it: the same files,
  the same network, the same limits.

## What an agent keeps

- **Its home folder,** `/home/user`, is kept between the commands of a box and goes with the box. A mark does not
  seal it and going back does not change it. A fork starts with an empty one.
- **A key for its model** is best named with `--secret NAME@HOST`: the agent then holds a stand-in, and the value
  is put in on the way to that host. That works for a key that is sent in a header or in the address. A sign-in
  that lives in a file in your own home folder is not in the box.

## What it changed, and taking its work out

What a box writes never reaches your folder. It comes out when you take it out.

```console
$ cardboard changed fix
added    /usr/bin/rg
added    /home/me/code/app/tests/test_parse.py
changed  /home/me/code/app/src/parse.py
$ cd ~/code/app && cardboard diff fix | git apply      # as a patch, to read first
$ cardboard take fix                                   # or all of it, written into the folder
taken out of fix into /home/me/code/app: 2 files written, 0 deleted
```

- **`cardboard changed NAME [FROM [TO]]`** lists the files the box added, changed and deleted, by the paths the box
  knows, its system's first. Without a mark it is everything since the box was put up, with what it has written
  since its last mark. `FROM` and `TO` are marks: `cardboard changed fix 2` is what came after mark 2, and
  `cardboard changed fix 1 2` what lies between the two. It can be asked while a command runs.
- **`cardboard diff NAME [FROM [TO]]`** writes the same for the box's work as a patch, with paths as a patch for
  your folder has them. `git apply` and `patch -p1` both take it. It needs the program `diff`, and a box in which
  no command is running.
- **`cardboard take NAME [FROM [TO]] [--to DIR]`** writes the box's work into its folder, or into `DIR`: every
  file `changed` lists of the work is written there as the box has it or deleted there, with its mode, and a link
  as the link it is. It carries what a patch does not. Nothing is written through a link in the folder, and where
  the box has a file and the folder still has a folder with files in it, nothing is thrown away and it says so.
  A folder that is left empty stays. It needs a box in which no command is running.
- **What a patch does not carry is said on standard error:** a link, a file that is not text, and that a new file
  may be run as a program. Nothing a link leads to is ever read. What the box's system gained is no part of a
  patch for your folder; `changed` names it.
- **A file that was written again with what it held is no change,** and a file whose mode changed is one.
- **From one mark to another only where the one leads up to the other.** After `cardboard back`, what was sealed
  on the way lies on another branch, and `changed` says so.
- Folders are not named for themselves: an empty folder that was made or removed is in neither.

## What it needs and was not given

Enter the box with `--ask`, and the agent can ask for a host while it works,
`cardboard ask host HOST --why WORDS`, and for more memory or more processes than the box was given. The refusal it gets for a host that is not on its list names that command,
so an agent that reads what its tools print finds it by itself. You answer with `cardboard answer`.
See [`gate.md`](gate.md#asking-from-inside).

## What it did

Everything above is written down as it happens, outside the box: each command with how it ended, the hosts it
asked for, the values that were put in, and each mark with the files it sealed. `cardboard log NAME` reads it.
See [`record.md`](record.md).

## For a program that starts boxes

A harness starts boxes with the same commands a person types. What it reads back comes as JSON, one object in a
line, with what has nothing in it left out:

| Command | One line for each |
|---|---|
| `cardboard list --json` | box: `name`, `made`, `image`, `of`, `shown`, `at` (the mark its tops lie over), `marks`, and `running` while a command runs in it |
| `cardboard history NAME --json` | mark: `n`, `over`, `when`, `label`, `layer`, and `here` or `under` for where the box is |
| `cardboard changed NAME [FROM [TO]] --json` | file: `how` (`added`, `changed` or `deleted`) and `path` |
| `cardboard log NAME --json` | thing the box did, see [`record.md`](record.md) |
| `cardboard asked NAME --json` | asking that waits, see [`gate.md`](gate.md#asking-from-inside) |
| `cardboard image list --json` | image: `name`, `made`, `from`, `checksum` |
| `cardboard machine --json` | thing this machine has or lacks: `state`, `what`, `how`; and last `{"boxes": true}` or `false` |

A command in a box is `cardboard in`: its output is the command's, its exit code the command's, and what else there
is to know of it is in the record under the command's `id`. What a command lists is no interface to build on
without `--json`: the words may change.

## What has been run

The tests run a program in a box that hands on what it reads, with every value a byte can have and more bytes than
a pipe holds, as the first command of a box and as one that joins. The `box` job of CI runs Python in a real image
at the folder's own path, beside Docker and Podman; [`measured.md`](measured.md) has its timings.

No agent has been run in a box from start to end yet. What one needs that is missing is not known until that is
done, and it is the next thing to do.
