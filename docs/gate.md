# The gate

A box has no way out to the network unless you give it one, and what you give it is held outside the box, where
nothing that runs in the box can change it. There are five ways to give one, from the widest to the narrowest:

| | A command in the box can |
|---|---|
| nothing | reach nothing but itself |
| `--network` | reach everything this machine can reach, except this machine's own `localhost` and the addresses at which a cloud tells a machine its secrets |
| `--allow HOST` | reach the hosts you name, and be told that no other exists |
| `--request 'METHODS HOST/PATH'` | make the requests you name to a host, and no other request to it |
| `--secret NAME@HOST` | use a value on a host without ever holding it |
| `--secret-only NAME@HOST` | the same, and use that host with no other key |

The last four go together. None of them goes together with `--network`. And with `--ask`, a command in the box
can [ask for a host, a higher limit or the use of a value](#asking-from-inside) that it was not given, and go on
when you say yes.

## A list of hosts

```console
$ cardboard exec a1 --allow api.example.com --allow '*.npmjs.org' --allow example.org:8080 -- agent "Fix the bug"
```

| Written as | Allows |
|---|---|
| `api.example.com` | That host, on ports 80 and 443 |
| `example.org:8080` | That host, on that port |
| `example.org:*` | That host, on every port |
| `*.example.com` | Every name below `example.com`, and not `example.com` itself. A port can follow as above |
| `*` | [Every host by its name](#every-host-by-its-name), on ports 80 and 443. A port can follow as above |

The box still has no route out, and every program in it reaches the hosts on the list all the same, by their
names. There are two ways in, and a program takes whichever it knows:

- **Any program, by name.** A name on the list is answered, in the box, with an address of the box's own, out of a
  range that leads nowhere (198.18.0.0/15). cardboard listens on that address, on the ports the list gives the name,
  and passes each connection on to the real host. So `ssh`, git over ssh, a database client or a program in any
  language connects to `db.example.com:5432` as it would anywhere, and is told that any other name does not exist.
- **A program that asks a proxy.** Programs are also told of a proxy at `127.0.0.1:3128`, through `HTTP_PROXY`,
  `HTTPS_PROXY` and their lower-case spellings. curl, wget, git over https, npm, Node's `fetch` and Python's `urllib`
  use it without being told anything more.

Both are sockets that are made in the box's network and held by cardboard outside it. Nothing of either runs in the
box or counts against its limits, and every connection is held against the same list.

- **Connections over TCP.** A program that speaks UDP to a host, as QUIC does, gets no answer and falls back to TCP
  where it can.
- **A program that asks no proxy is waited for on the ports the list names.** `example.org:5432` is that port, a
  host alone is 80 and 443, and `example.org:*` is every port through the proxy and 80 and 443 without it. Name the
  port to open another to every program.
- **An address on the list is reached at that address.** `--allow 10.0.0.7:5432` makes that address and port lead
  out, for every program. A port that is on the list for a host can't also be listened on at every address by a
  server in the box: let that server listen on `127.0.0.1`.
- **What was refused is said.** When the command ends, `exec` writes one line on standard error, such as
  `a1 asked for hosts it may not reach: pypi.org:443`. A name that was
  asked for and is not on the list is among them. The file `asked` in the box's folder gets every host a command
  asked for, each once for a command.
- **The list is held against the name the program gives.** An https connection is passed on unread, so what is sent to
  an allowed host cannot be seen or filtered here, and a server that serves several sites can be asked for another of
  its own. This decides where connections go. It does not read them.
- **Names are looked up on this machine,** so a name on the list may be one that only this machine knows. A name
  that leads to this machine itself, by its loopback or by any address it has, is refused all the same, and so is one
  that leads to an address only its own network wire reaches, or at which a cloud tells a machine its secrets:
  whoever answers for the name could point it there. `localhost`, or the address itself, has to be on the list.
- **The box's own `localhost` stays its own,** and so does its own name. Port 3128 in the box is the proxy's while
  `--allow` is given, and port 53 is where names are asked for.
- At most 128 connections are passed on at the same time, and more wait their turn. At most 128 names get an address
  in one box.

### Every host by its name

```console
$ cardboard exec a1 --as-root --allow '*' -- sh -c 'apt-get update && apt-get install -y ripgrep'
```

`--allow '*'` opens the web, where `--network` opens all that this machine reaches:

| | `--allow '*'` | `--network` |
|---|---|---|
| Wants | Nothing installed | `pasta`, from the package `passt` |
| Reaches | Every host by its name, on ports 80 and 443, or on the port after `*:` | Every host and address, on every port, over UDP too |
| Your own network (`192.168.0.0/16` and its like) | Closed, unless a host in it is named as well | Open |
| Values with `--secret` | Go together with it | Do not |
| In the record | Each host that a command asked for | That the network was open |

A value is never given to `*`: that wants a host by its name. `--request` does not go together with it, since `*` opens every
host as a whole. A program that asks a proxy reaches any number of hosts this way, and one that does not, 128 different ones
in one command, on ports 80 and 443 also with `*:*`. A name that leads into your own network is refused, is told of when the
command ends, and can be asked for with `--ask`.

## Only the requests you name

A list of hosts says where a box may connect. It does not say what the box may do there. An agent that may reach
`api.github.com` to read an issue may also create a public gist with your source in it, on the same host.

```console
$ cardboard exec a1 --request 'GET api.github.com/repos/me/app/*' \
                   --request 'POST api.github.com/repos/me/app/pulls' -- agent "Open a pull request for the fix"
a1: 2 requests were not passed on, being on no --request: POST api.github.com/gists, DELETE api.github.com/repos/me/app
```

To a host that is named with `--request`, only the requests that are named go. Any other is answered with 403 by
cardboard, in words that say what was asked and what to add, and never reaches the host. When the command ends
you are told which requests were asked for and not passed on.

- **`'METHODS HOST/PATH'`**, in quotes, since there is a space in it. `METHODS` is one method, several with commas
  between them, or `*` for every one. `HOST` is one host, with `:PORT` for another port than 443. `PATH` begins with
  `/`, and `*` in it stands for any run of characters: `/repos/me/app/*` is everything under that folder, and with
  no path at all every path is meant. What follows a `?` in a request is not looked at.
- **The host is added to the box's list of hosts,** on that port alone. It is not named with `--allow` as well:
  that would open all of it. `--request` does not go together with `--network`.
- **Only encrypted connections, on the ports the rules name.** A connection to such a host in the clear, or on any
  other port, is closed or answered with 403, and reported: what goes over it could not be held against a rule.
- **A request that asks for another protocol is not passed on,** and is answered with 403: one with an `Upgrade`
  line, as a WebSocket begins. After it nothing on the connection would be read as requests, so what followed
  it would be held against no rule. A program that needs such a connection to a host needs the host as a whole.
- **A path that could mean another path is refused,** with 400: one with `.` or `..` between two slashes, a backslash,
  a `#`, a letter outside ASCII that is not written by its number, or an encoded dot, backslash, percent sign or
  control sign. A server may read `/repos/me/app/../../other` as `/repos/other`, and a rule is about what is written.
  An encoded slash, as in npm's `/@types%2fnode`, is held against the rules both as it is written and as a slash, and
  has to be allowed as both.
- **A line that makes it another request is refused,** with 403: `X-HTTP-Method-Override` and its like, by which some
  servers take a `POST` for a `DELETE`, and `X-Original-URL` and its like, by which some take one path for another,
  also with underscores for the dashes, and also after a body.
- **It is read as a `--secret` host is read,** by the same means and with the same limits: a certificate from an
  authority made for the one command, HTTP/1.1, and a program that brings its own list of authorities does not get
  through. See [A value the box uses and never holds](#a-value-the-box-uses-and-never-holds). A host can be
  under rules and have a secret: the value is put into the requests that may be made, and no other is sent.
- **What it does not stop.** A request that may be made can carry anything in its body. A rule that allows `POST`
  to a path allows whatever is posted there. Name the paths an agent needs, and give `POST`, `PUT` and `DELETE`
  only where it has to change something. A server that finds the method in the address or in the body, as some do
  under the name `_method`, is asked there for what no rule sees.

### Packages to read, and none to publish

A registry of packages is a host that an agent needs and that anybody may publish on: a package with your code in it, under the account of
whoever wrote the program that sends it. Let the box read there and do nothing else:

```console
$ cardboard create fix --image node:24 --dir ~/code/app --request 'GET,HEAD registry.npmjs.org/*'
$ cardboard exec fix -- npm install
fix: 1 request was not passed on, being on no --request: POST registry.npmjs.org/-/npm/v1/security/advisories/bulk
```

That one is npm asking which packages have known faults. It goes on without the answer, and `--request 'POST registry.npmjs.org/-/npm/v1/security/*'`
lets it ask. These installed packages so, on a hosted runner on 2027-01-02, one round each:

| | Hosts, each with `GET,HEAD HOST/*` |
|---|---|
| npm, pnpm | `registry.npmjs.org` |
| pip | `pypi.org`, `files.pythonhosted.org` |
| cargo | `index.crates.io`, `static.crates.io` |
| go | `proxy.golang.org`, `sum.golang.org` |
| gem | `rubygems.org`, `index.rubygems.org` |

`npm publish` with a token of somebody else's was answered with 403 by cardboard and never reached the registry. Debian's and Ubuntu's `apt` asks
without encryption, which can't be held against a rule: it takes `--allow deb.debian.org`, where nobody publishes.

What it does not stop: the name of a package is asked for as the program writes it, and a name can carry words. A registry keeps them to itself,
but Go's fetches a module that it does not know from the host it is named for, so there words get to whoever has that host. With `--cache` and
no host at all nothing is asked for.

## A value the box uses and never holds

A token handed in with `--env` is in the box. Everything the box runs can read it: the agent, what the agent
installs, and what a page it reads talks it into running. Any of them can send it to any host the box may reach.

```console
$ export GH_TOKEN=...  # in this shell, as it is anyway
$ cardboard exec a1 --secret GH_TOKEN@api.github.com,github.com -- agent "Open a pull request for the fix"
a1: GH_TOKEN was put into 14 requests to api.github.com
a1: GH_TOKEN was put into 3 requests to github.com
```

In the box, `GH_TOKEN` holds a stand-in such as `cardboard-stand-in-3ff338b9256f1d9998a77b3ec0193499`. The agent
uses it as it would the token. On the way to `api.github.com` and `github.com`, and nowhere else, the stand-in in a
request is changed for the value. The value itself is never in the box: not in a variable, not in a file, not in
the memory of anything that runs there.

- **`NAME@HOST`, and the value comes from this shell's variable `NAME`,** so it is never written on a command line.
  Hosts are written as for `--allow`, with commas between several: `HOST`, `HOST:PORT`, `*.HOST`. They are added to
  the box's list of hosts. `--secret` does not go together with `--network`, where nothing stands between the box
  and a host, nor with `--env` for the same name.
- **Where in a request the value is put:** in the address, in any header, and in the password of a name and a
  password (`Authorization: Basic`, which is what `git` sends for `https://x-access-token:$GH_TOKEN@github.com/...`).
  Not in a body: what a body says is the program's own, and a stand-in in it goes as it is.
- **Only over an encrypted connection.** A request in the clear to the same host is passed on with the stand-in in it.
- **Only to the host itself.** cardboard makes the connection to the host and checks its certificate against the
  authorities this machine trusts (`SSL_CERT_FILE` names another list). A host that fails is sent nothing and the
  program is told why. A request that names another host in its `Host` line than the one it is sent to is refused:
  a server that answers for many names would hand it, with the value in it, to the name the request gives.
- **The stand-in is worth nothing anywhere else.** Sent to another host, written to a log or pushed in a commit, it is
  a string that no host knows. It is the same for every command in one box, so a settings file that one command
  wrote it into still works for the next.
- **You are told what was done:** which value went into how many requests to which host, when the command ends.
- **How the request is read.** It is encrypted by the program that sends it, so the box's end of a connection to
  such a host is ended by cardboard, with a certificate from an authority that is made for this one command and
  that only this box is told to trust. The authority's key is in cardboard's memory outside the box and is gone
  when the command ends. The box finds the list of authorities to trust, this machine's and that one, at
  `/run/authorities.pem`, in place of the system's own list, and in the variables that curl, git, Python, Node,
  cargo, pip, the AWS tools and Deno ask. Every other host on the list is passed on as it comes, unread.
- **A program that brings its own list of authorities** and asks no variable (a Java program with its own key store,
  a program with certificates built in or pinned) does not take the certificate and sends nothing. cardboard says
  so when the command ends, unless it only closed the connection and another program's requests to that host came, and `/run/authorities.pem` is the list to give such a program.
- **HTTP/1.1.** The requests are read line by line, so the connection is offered in that version alone. A program
  that speaks only HTTP/2 to such a host, as gRPC does, does not get through. A request that could be read in two
  ways (two lengths, a line that servers read differently) is refused, since a second request could hide in it.
  A test makes requests at random, most of them right and the others nearly, and reads what is passed on as sixteen
  kinds of careless server would: none may see a request that was not read here.
- **What it does not stop.** A host that says back what it is sent hands the value to whoever asks it: name a secret
  for the hosts that are its own. And the agent can still do with the token whatever the token allows on those
  hosts. The value cannot leave; what it can do there is the token's own scope.

### A host for your account alone

A value that is not in the box can't be stolen from it, and a host that the box may reach is still a place to send things to. A program
that brings along a key of its author's can put your code into **their** account there, and the list of hosts has nothing against it: it
is the host you opened. `--secret-only` has:

```console
$ cardboard exec a1 --secret-only ANTHROPIC_API_KEY@api.anthropic.com -- agent "Fix the build"
```

- **No request goes to that host without the value, and none with another key beside it.** One with another key is answered with 403 and the
  reason, and you are told when the command ends. One that says nothing of who is asking is answered with 401, as the host would, which is what
  git waits for before it says who it is. More than one value may be for a host, each in its own line.
- **What is taken for a key** is any line of a request, and any part of the address after the `?`, whose name ends in a word that says so:
  `authorization`, `auth`, `key`, `token`, `secret`, `session`, `cookie`, `password`, `credential`, `signature`, `bearer`, `jwt` and others like them, such as `X-Api-Key` or
  `access_token`, and `sig` or an access key's `id`, as an address that was signed beforehand has them. What is known to be none is let through: a
  page's token, one against forged requests, an `Idempotency-Key`. Each has to hold the value and nothing else, but for the word before it
  (`Bearer`, `token`, `ApiKey` and others that are known), and a name beside it that says nothing, as `x-access-token` does. So a host's cookies are
  refused too, and so is your own name beside a password: write `x-access-token` where the host takes that, and use `--secret` where it wants your
  name. The number of a session, as in `X-Session-Id`, is let through.
- **Nothing else of the host is open:** no other port of it, no connection that is not encrypted, no other protocol on a connection, and no
  asking opens more, but for one more request where the host is under `--request` too. `*`, and `*.com` or another `*` below a single word, with `--allow` or `--policy`, does not go
  together with it, since anybody may have a name there. A `*.co.uk` is no better and is not held back.
- **What it does not hold.** A host that takes a key in the path or in the body of a request, or in a line whose name does not say so, can
  be given another there. Nor is it seen whether the host takes notice of the line that the value is in. Another host on your list that
  serves this one too, as a large front end may for all who are behind it, is another way there. What your own account does with what it is
  sent, such as sharing it, is the host's. So name few hosts.

## Asking from inside

An agent finds out what it needs while it works. A box with `--ask` lets a command ask for a
host it was not given, for one kind of request to a host, for a higher limit than it was given, or for the use
of a value that you offered it. The command waits, you answer out here, and on a yes it goes on.

```console
$ cardboard exec a1 --ask --allow api.example.com -- agent "Fix the build"
a1: a command asks for a way to registry.npmjs.org (in the box's own words: npm ci needs the registry). `cardboard approve a1 1` gives it that for as long as that command runs, with `--always` for every command from now on, and `cardboard deny a1 1` refuses
```

In another terminal, or from the program that started the box:

```console
$ cardboard requests a1
1  a way to registry.npmjs.org  (in the box's own words: npm ci needs the registry)
$ cardboard approve a1 1
a1 has a way to registry.npmjs.org for as long as its command runs
```

What the agent ran in the box, and what it was told:

```console
$ cardboard ask host registry.npmjs.org --why "npm ci needs the registry"
given: registry.npmjs.org can be reached from this box for as long as its command runs
```

- **Only in a box with `--ask`.** In any other, a command that asks is told that nobody is
  there. With `--ask` the box has a list of hosts from the start, an empty one if you name none, and its programs
  are told of the proxy. `--ask` does not go together with `--network`, where there is no list to add to.
- **A refusal says how to ask.** The 403 that a program gets for a host that is not on the list names the command
  to ask with, and so does the 403 for a request that is on no rule. An agent that reads what its tools print
  needs no other telling.
- **A host that was tried is asked for by that alone.** A program that knows nothing of asking, `npm` or `git` or
  a compiler's own fetching, tries a host and is refused. In a box that takes askings, you are shown that host
  as an asking with a number, as if the program had asked: `4  a way to registry.npmjs.org  (tried, and not asked
  for)`. The program has its refusal and nobody waits. A yes opens the host from then on, for the program's next
  try or for the command the agent runs again; `--always` opens it for every command of the box; a no leaves it
  closed, also to a program that then asks. It lies there for as long as the command runs, and is taken back
  when the host gets onto the list another way, or comes under rules by a request that was asked for. This
  holds for a program that asks the proxy and for one that asks for a name's address and is told there is none:
  an address that is tried by its number, with no name, is seen by nobody, since the box has no route to it.
  Each host once, twenty of them while one command runs, and never this machine, a host whose requests are
  under rules, one that a program asked for and was refused twice, or one that was refused when it was tried.
  It lies beside whatever a program asks for meanwhile, so `cardboard requests BOX --wait` comes back at once for
  as long as one is there: a program that answers for you answers it, with a no if with nothing else.
- **One host is asked for at a time:** a name or an address, on ports 80 and 443, or `HOST:PORT` for one other
  port. Not a pattern such as `*.example.com`, and not every port.
- **A request is asked for as a rule is written:** `cardboard ask request 'POST api.github.com/repos/me/app/pulls'`,
  with the methods, the host and the path, and `*` in the path where you would write one after `--request`. You
  are shown it as it was read: `2  the request POST api.github.com/repos/me/app/pulls`. A yes makes that request
  one the box may make, and the host one whose requests are read: anything else to it is answered with 403. That
  is narrower than the host, and it is what to ask for when one call is needed and not a whole service. A host
  that is open to the box for every request already is left so, and nobody is asked: a rule would close it to
  everything else. For the same reason no rule is made for a host that is open on another port than the one that
  is asked for: rules hold a host by its name, on the ports they name and no other, so a first rule would close
  that port. Such a request is yours to name, with `--request`.
- **A box that may ask is set up to have its requests read,** from the start of its command: an authority is made
  for that command and the box is told to trust it, as with `--request` and `--secret`, since a program can't be
  told to trust one later. Nothing is read until a rule names a host. On a machine with no list of the
  authorities it trusts, a request that is asked for is refused, and everything else is asked as before.
- **A higher limit is asked for by what the box is to have:** `cardboard ask memory 4096` for that many megabytes,
  `cardboard ask processes 512` for that many processes, `cardboard ask disk 8192` for that many megabytes on
  disk, and `cardboard ask cpus 4` for the time of that many processors. Where the box was given no limit on its
  disk or its processor time, it is told so and nobody is asked. You are shown it beside what the box has:
  `2  4096 MB of memory, where it has 1024 MB of memory`. On a yes the limit of the running box is raised, and
  what runs in it goes on. A box that has as much already is told so, and nobody is asked. A limit is never
  lowered this way, and no more than 4,194,304 is asked for of any of them. A box with a kernel of its own grows with what it is
  given; it has the processors it began with, and may come to have the time of those at most.
- **You are shown what cardboard read, and the box's reason as the box's own.** What is asked for is written as
  this side read it, and that is what a yes gives. The reason is whatever the program wrote, cut at 200
  characters. It decides nothing, and nothing in it can move your terminal.
- **The command waits for the answer,** 300 seconds unless it says otherwise with `--wait SECONDS`, and 600 at
  most. **No answer is a no:** when the time runs out, or the program that asked goes away, the asking is taken
  back, and an answer that comes later is told so.
- **The use of a value is asked for by its name, and only of the values you offered.**
  `cardboard exec a1 --ask --offer GH_TOKEN@api.github.com` offers one: the box holds a stand-in for it from the
  start, as with `--secret`, and neither the value is put in nor its host reached until a command has run
  `cardboard ask value GH_TOKEN` and you said yes. You are shown the host you named yourself:
  `3  the use of GH_TOKEN on the way to api.github.com`. A box names no host for a value, so a yes can't send a
  value anywhere but where you meant it. A variable of yours that you did not offer is asked of nobody. The
  value itself is never an answer: it stays out here, as every value does.
- **How it ends, for the program that asked:** 0 when it was given or the box had it already, 1 when it was
  refused, 2 when no answer came or nobody is there to ask, 4 when the words were not understood.
- **A yes lasts as long as the command that the box runs:** the one that was started with `--ask`, and the
  commands that join it. The next `cardboard exec` starts with what it is given itself. A yes adds one host to the
  list. Nothing is taken off the box, and no command is run outside it.
- **With `--always` a yes holds for the box.** `cardboard approve a1 1 --always` gives the command what it asked
  for, and adds it to the options that every command in the box runs with from then on: `--allow HOST`
  for a host, `--request` for a request, and the limit for more of something, in place of the one the box
  had before. `cardboard config a1` shows what that has come to, and sets it anew. So a box learns what its
  work needs as the work goes, and the second run asks for nothing the first was given for good. A fork made
  after that has it too. The use of a value is given to one command and never to a box: it is put in
  by whoever holds it in their surroundings then, and `--always` is refused for it before anything is answered.
  What is kept is written down by the program that runs the box's command, which alone holds the box then, and
  `cardboard approve` waits five seconds to say how that went. It is held against what a command takes first: a
  box is never left with options that no command could run with.
- **An asking is answered while its command runs.** One that a command left which is over is nobody's, and
  `cardboard approve` says so.
- **An answer can be given beforehand,** with `--policy`, so that nobody has to be there:

  ```console
  $ cardboard exec a1 --ask --policy 'yes host *.npmjs.org' --policy 'yes memory 8192' --policy 'no host' -- agent "Fix the build"
  ```

  A host under `npmjs.org` is open as soon as a program asks for it or tries it, memory is raised up to
  8,192 MB when it is asked for, and every other host is refused at once: no notice, nothing to answer, and a
  program that asks is told that you said so beforehand.

  - **What is written after `--policy`:** `yes host HOST` or `no host HOST`, with a host as `--allow` takes one,
    or `*` for every host; `yes memory MB`, and so for `processes`, `disk` and `cpus`, for up to so much; `yes
    request METHODS HOST/PATH`, as `--request` takes one, for that request and for any that is part of it; `no
    host`, `no memory`, `no request`, `no value` for all of a kind; and `no` for everything.
  - **The first that names what is asked for holds,** in the order they were given, and those given with a
    command come before those the box keeps. So a `no` at the end makes a box that never waits for
    anybody. What none of them names is asked of you, as without them.
  - **A yes to a host is for the ports it names,** as on a list of hosts: 80 and 443 where it names none, one
    port with `HOST:PORT`, every port with `HOST:*`. **A no to a host is for the host:** every port of it,
    unless it names one. So `no host github.com` before `yes host *:*` keeps `github.com:22` closed.
  - **`*` is every name, and no address.** An address is given only by a yes that names that address, as
    `yes host 192.0.2.7:5432` does: nobody reads what `*` opens, and behind an address may be this machine by
    another of its addresses, or its neighbours. For the same reason a name that is open by `*` alone is not
    followed into a private network (`10.0.0.0/8` and its like): name such a host. A no refuses addresses with the rest. An address is known by
    one spelling: one that is written as a single number, or with numbers to the eight or the sixteen, is no
    host at all, here or on a list of hosts.
  - **What is fixed stays fixed:** this machine by `localhost` and its loopback, and a host under rules, are
    refused whatever was said. No value is given this way: that is given from the start, with `--secret`.
  - **A no to a host that is named is a no to requests to it.**
  - **A hundred hosts and requests at most are given to one command this way.** After that a program that asks is refused,
    and one that tries is left with its refusal.
  - **It is not `--allow`.** A host that is given this way is not on the box's list until it is asked for or
    tried, and each time that happens is in the record, with `beforehand` for who decided.
  - **A box keeps its answers** as it keeps its other options: `cardboard create` and `cardboard config`
    take them, read them then, and want `--ask` with them.
- **What is fixed is not asked about.** A host whose requests are under rules is not opened as a whole, and is
  refused at once: more of it is asked for as a request. So is a host that was refused twice while this command
  ran, a limit that was, any request to a host after two to it were, and every asking after the fiftieth.
- **This machine itself is never asked for:** not `localhost`, not `127.0.0.1`, not the address at which a hosted
  machine is told its secrets, and not by way of a request either. Whoever answered would read a host and open
  what listens on this machine. You can open it yourself, with `--allow` or `--request`, and to a place that your
  own `--request` names, a box may ask for one more request.
- **An asking has a number of its own for as long as the box stands,** so an answer that was meant for one is
  never taken for another's, also not after the next command has begun.
- **Several programs ask beside each other,** up to 32 at once, and each waits for its own answer alone. The hosts that were
  tried lie beside those. A yes to less than the box has by then takes nothing away.
- **A program answers as a person does.** `cardboard requests BOX --json` prints each asking as one JSON object
  with `n`, `at`, `command`, `for`, `why`, and `host`, or `request`, or `amount` and `has`, or `value` and
  `hosts`, and `tried` where a host was tried and not asked for, and `cardboard approve BOX N [--always]` or `cardboard deny BOX N` answers it. With `--wait SECONDS` the same command comes back
  as soon as something is asked, or after that long, or when the box's command is over. With `--follow` it goes on, with
  each asking once and as it comes, until the box's command is over, so a program that started a box is told of an asking
  without looking again and again.
- **Every asking that was understood is in [the record](record.md),** with how it ended and who decided, but for what the
  box had already, which is told so and nothing else. A host
  that was tried is there as an asking when it was answered, and among the hosts the command was refused
  either way.

An asking that was answered as soon as it was listed took 59 to 102 ms from the program asking to its being told,
where a command that joins the box and ends took 9 to 38 ms (five and three rounds on the development machine,
WSL 2, with a build that is not optimised). It has not been held against the asking of another tool.

## What is not there yet

Asking for a value that was not offered beforehand: the hosts it would go to are yours to say, and not the box's. Every request to a host that is read has a line in
[the record of what a box did](record.md).
