# The record

Every box keeps one record of what it did: that it was created, each command with how it ended, each mark with
what it sealed, each fork and each going back. It is one list, in the order things happened.

```console
$ cardboard audit fix
2026-12-28 11:20:00  created on the image node:24, with /home/me/code/app at its own path
2026-12-28 11:20:04  492ede41 began: npm ci  (as root, with a way to registry.npmjs.org)
2026-12-28 11:20:19  492ede41 ended with 0 after 14.71 s; asked for and on its list: registry.npmjs.org:443
2026-12-28 11:20:19  mark 1 "set up", over the start: 4012 files written, 0 deleted
2026-12-28 11:20:25  e6310412 began: agent 'Fix the failing test'  (with a way to api.example.com, with the use of KEY@api.example.com)
2026-12-28 11:20:31  e6310412 asked api.example.com for POST /v1/messages: sent on, with KEY put in
2026-12-28 11:20:33  e6310412 had 200 from api.example.com for POST /v1/messages
...
2026-12-28 11:31:02  e6310412 ended with 0 after 636.9 s; asked for and on its list: api.example.com:443; asked for and refused: pypi.org:443; KEY was put into 41 requests to api.example.com
2026-12-28 11:31:07  mark 2, over mark 1: 3 files written, 1 deleted
```

`cardboard audit BOX --json` prints the lines as they are kept, each one JSON object, for a program to read. With
`--follow` it goes on with each line as it is written, until the box is removed or nobody reads it any more.

## Where it is kept, and who can write it

- **Outside the box.** It is the file `record.jsonl` in the box's folder under `~/.local/share/cardboard/boxes/`.
  Nothing that runs in the box can read it or change it.
- **A line is added whole and never changed.** Commands that run beside each other in one box each add their own.
- **No command runs that could not be written down.** The line that says a command began is written before the
  command starts, and if it can't be, the command is not started. If a later line can't be written, how a command
  ended or what a mark sealed, that is said on standard error and what was done stays done.
- **It goes with the box, unless you keep it.** `cardboard rm` deletes it with everything else of the box.
  `cardboard rm BOX --records DIR` lays it into that folder first, as `NAME.jsonl`, over no file that is there, and
  removes nothing when it can't. `cardboard audit --file DIR/NAME.jsonl` reads it from then on.
- **A fork has a record of its own,** which begins with the box and the mark it was forked from.
- **Nothing in a box can alter it. Whoever can write your files can,** and the next section says what shows it.

## Whether it is as it was

Each line has in it the checksum of what came before, so that the last one stands for them all.

```console
$ cardboard audit fix --check
9f2c5d0e7a41b8c36d1f0e95a7b24c8813f6ade0529b7c4417e08d3b6a5f1c72
$ cardboard audit fix --check 9f2c5d0e7a41b8c36d1f0e95a7b24c8813f6ade0529b7c4417e08d3b6a5f1c72  # later
fix: as it was up to line 41
```

- **Keep the checksum where the record is not:** in a ticket, a commit, another machine. Then a line that was changed,
  added or taken out up to it is found, and it ends with 4. It says which line, except where that is the last one the
  checksum stands for, or where somebody worked out the later checksums anew.
- **Without a checksum that was kept it shows little.** Somebody who can write the file can also work every checksum
  out anew. What it finds then is a file that was damaged, or changed by somebody who did not take that trouble.
- **It says nothing of what came after** the line it was taken from. That the end of a record was cut off is not found.
  Where a later line is not what the next one was written after, that is said beside the answer.
- A line that an earlier build of cardboard wrote, or that was cut off, says nothing of what came before it. The next line
  then has the checksum of the whole text before it, so that such lines are held too. How many there are is said.

## The lines

Every line has `after`: the SHA-256 of the line before it without its line break, or of all the text before it where that
line has no `after`, and an empty text in the first line. Lines of an earlier build have none. Every line has `at`, the time in UTC to the thousandth of a second, as `2026-12-28T11:20:00.941Z`, and `what`,
which is one of the kinds below. What has nothing in it is left out of a line: no empty list, no missing value.
A reader takes a name that is not there as nothing, and passes over kinds and names it does not know, since more
will come.

| `what` | When | What it holds |
|---|---|---|
| `made` | The box was created | `image`, `of` (the folder), `shown` (its path in the box when that is not `/work`), `frozen`, `boundary` (`landlock` or `vm`), `enters` (the options it keeps), `caches`, the names of those it shows, and for a fork `from` with `box` and `mark` |
| `held` | What holds the box was changed, by `cardboard config BOX --boundary` | `boundary`, which is `vm` for a kernel of its own |
| `with` | The options that every command runs with were set, by `cardboard config` or by a yes with `--always` | `enters`, the options as they were given, without the values of variables |
| `command` | A command is about to start | `id`, `called`, the name it was started under where it has one, `words`, `env` (the names of the variables it was handed), and what it was given: `as` (`user` or `root`), `network` (`none`, `hosts` or `all`), `allow`, `values`, `alone` (those of them with `--secret-only`), `requests`, `tools`, `limits`, `ask` when the box took askings, and `offers`, the values that were offered and not given. Where the box ran with no cgroup, `watched` is there: its memory and its processes were looked at four times a second, and not held by the kernel. A command that joined a running one has `joined` in place of those, which are the running one's |
| `ended` | That command has ended | `id`, `code`, `seconds`, `over`, and for a command that did not join: `cpu_seconds`, `memory_mb`, `hosts`, `values`, `kept_back`, `kept_back_named`, `closed`, `not_taken`. A command that could not be started has `problem` in place of `code` |
| `request` | A request to a host whose requests are read: one a value is for, or one under `--request` | `id` of the command, `method`, `host` (with its port where that is not 443), `path`, `values` (the names of those that were put in), and `refused` with the status it was answered with here when it was not sent on |
| `answered` | The host began to answer such a request | `id`, `method`, `host` and `path` as in the request's line, and `status`, the number it answered with |
| `asked` | A command asked from inside for a host, a request, a higher limit or the use of a value, and that was settled | `id` of the command the box was running, `n` (the asking's number, when somebody was asked), `for` (`host`, `request`, `memory`, `processes`, `disk`, `cpus` or `value`), `host`, or `request` as it is written, or `amount` and what the box `has`, or `value` and the `hosts` it was offered for, `why` (the box's own words), `answer` (`yes`, `no` or `none`), `by` (`answer`, `beforehand` for what `--policy` said, `rule` or `nobody`), `seconds` it waited, `tried` where a host was tried and not asked for, and `problem` when a yes could not be done |
| `mark` | A mark was made, by `cardboard tape`, or before a fork or a going back | `n`, `over` (the mark it lies over), `label`, `layer`, `written`, `deleted`, and `paths` with the first 200 of each |
| `forgot` | Marks were deleted, by `cardboard prune` | `up_to`, the mark that was kept with what came from it, and `marks`, how many were deleted |
| `forked` | A second box was made over this one's layers | `to`, `mark` |
| `cached` | What the box added to a cache was put into it, for others to read, by `cardboard cache add` | `cache`, its name, `layer` |
| `raced` | A command was tried several ways in forks of this box, by `cardboard race`, and that is over | `ways`, `first`, the box that passed first, `passed`, how many did, and `stopped` where the race was stopped. One that was stopped before every way was forked has no line |
| `image` | An image was made of what the box held | `image`, its name, `mark`, and `home` where the home folder is in it |
| `laid_together` | A box stood on more layers than one mount takes, and its older marks were laid together | `up_to` (the last mark that is in it), `layers` (how many were laid together), `layer` |
| `port` | A port of the box was passed on from a port of this machine | `inside`, `outside` |
| `back` | The box went back | `to`, the mark it holds again. Without it, what it stood on at first |

Of a command:

- **`id`** is the same in the line that says it began and the line that says how it ended. A command with no
  second line was cut off with cardboard itself, or is still running.
- **`code`** is the command's exit code, or 128 and the number of the signal that ended it.
- **`seconds`** is from the moment the command was written down to the moment it had ended, with putting the
  sandbox up and taking it away. `cpu_seconds` is the processor time of everything in the box meanwhile, and
  `memory_mb` the most memory it held at one time, where the kernel keeps that. For a box with a kernel of its own both are with what
  its machine takes.
- **`over`** names the limits it was stopped for: `memory`, `processes`, `disk`, `time`. One that went over
  its time has the `code` 124.
- **`hosts`** has `allowed` and `refused`: each host and port the command asked for, once, by whether it was on
  its list. That a host is among the allowed says the asking was let through, not that the host answered.
- **`values`** in the line of the end says which value was put into how many requests to which host:
  `{"name": "KEY", "host": "api.example.com", "requests": 41}`.
- **`kept_back`** is how many requests were not passed on, being on no `--request`, and `kept_back_named` the
  first twenty of them, as `POST api.github.com/gists`. `closed` and `not_taken` are the connections that were
  closed unread, with the requests that had another key than the one value that is for their host, and the hosts whose certificate a program would not take; [`gate.md`](gate.md) says when.

Of a mark:

- **`written`** counts the files and links in the layer the mark sealed: the new ones and the changed ones alike.
  **`deleted`** counts what the box deleted of the layers below.
- **`paths`** names them as the box knows them: the system's from `/`, the work's from where the folder is shown.
  A folder that was deleted and made again is among the deleted, with a `/` at its end, and what it holds now is
  among the written.
- The files are a mark's, not a command's. To know what one command changed, make a mark after it.

Of a request:

- **It is written down as it is read,** so the lines of a command's requests lie between the line that says it
  began and the one that says how it ended. One that was still on its way when the command ended may come after.
- **`path` is what the program wrote, up to a `?`.** What follows a `?` is not kept: a token is often there. The
  method is cut at 32 characters and the path at 1,000.
- **Without `refused`, its first lines were sent on to the host.** What the host answered is a line of its own, `answered`,
  with the number and nothing else of the answer. That line is missing where no answer came, and where it can't be told
  which request an answer is to: from the moment on a connection when a second request is sent before the answer to the
  first is over, or when an answer does not say where it ends. Requests that came at once with one that was refused were not
  sent on either, and are written down as refused with it.
- **No more than 10,000 requests of one command get a line,** and no more than 10,000 answers. The counts at the command's end are of all of them.
- A host that is only on the list of hosts, with no value and no rule, is passed on unread, and has no such lines:
  the end of the command says that it was asked for.

## What is never in it

- The value of a `--secret`: its name and its hosts are there, and how often it was put in.
- The value of a variable given with `--env`, to a command or to the box: its name is there.
- What a command read or wrote on its standard input and output.
- The body or the headers of any request or answer, and what follows a `?` in its address.

## What it does not hold yet

- **What a host answered, but for the number of its answer.**
- **Where a command connected under `--network`.** With the whole network open nothing stands on the way, so
  nothing is seen. The line of the command says `"network": "all"`.
- **The programs a command started.** That takes a tracer, which an ordinary user does not have.
- **What a terminal showed.**
- **An asking that was not understood.** Only what could be read as an asking is kept.

## Beside what other tools keep

As their own documents said on 2026-12-27. This was read, not tried. Docker lists the files a container changed
and keeps what it wrote, and keeps nothing of its commands or its connections. Docker's sandboxes log connections
by host. Codex writes an event for each decision of its proxy, without the path. nono records a session's
command, its file changes and its network events. None of the tools that were read kept commands, changed files,
connections, requests and the use of values in one list for one sandbox.

## What it costs

On the development machine (WSL 2, one round): a mark of 4,001 files and 200 MB took 0.029 s with its files read
for the record, and the line that names the first 200 of them is 6.5 kB long. The same mark took 0.019 s before
boxes kept a record, in another round on another day. With the checksum of what came before in every line, twenty
commands one after the other took 0.20 s there in each of five rounds, and 0.20 s in each without it. On a record of
100,020 lines they took 0.21 to 0.23 s, and `--check` read it in 0.44 to 0.45 s (three rounds). [`measured.md`](measured.md) has the rest.
