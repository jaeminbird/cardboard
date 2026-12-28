# The gate

A box has no way out to the network unless you give it one, and what you give it is held outside the box, where
nothing that runs in the box can change it. There are four ways to give one, from the widest to the narrowest:

| | A command in the box can |
|---|---|
| nothing | reach nothing but itself |
| `--network` | reach everything this machine can reach, except this machine's own `localhost` |
| `--allow HOST` | reach the hosts you name, and be told that no other exists |
| `--request 'METHODS HOST/PATH'` | make the requests you name to a host, and no other request to it |
| `--secret NAME@HOST` | use a value on a host without ever holding it |

The last three go together. None of them goes together with `--network`.

## A list of hosts

```console
$ cardboard in a1 --allow api.example.com --allow '*.npmjs.org' --allow example.org:8080 -- agent "Fix the bug"
```

| Written as | Allows |
|---|---|
| `api.example.com` | That host, on ports 80 and 443 |
| `example.org:8080` | That host, on that port |
| `example.org:*` | That host, on every port |
| `*.example.com` | Every name below `example.com`, and not `example.com` itself. A port can follow as above |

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
- **What was refused is said.** When the command ends, `in` writes one line on standard error, such as
  `a1 asked for hosts it may not reach: pypi.org:443`. A name that was
  asked for and is not on the list is among them. The file `asked` in the box's folder gets every host a command
  asked for, each once for a command.
- **The list is held against the name the program gives.** An https connection is passed on unread, so what is sent to
  an allowed host cannot be seen or filtered here, and a server that serves several sites can be asked for another of
  its own. This decides where connections go. It does not read them.
- **Names are looked up on this machine,** so a name on the list may be one that only this machine knows. A name
  that leads to this machine itself, or to an address that only its own network wire reaches, is refused all the same:
  whoever answers for the name could point it there. `localhost`, or the address itself, has to be on the list.
- **The box's own `localhost` stays its own,** and so does its own name. Port 3128 in the box is the proxy's while
  `--allow` is given, and port 53 is where names are asked for.
- At most 128 connections are passed on at the same time, and more wait their turn. At most 128 names get an address
  in one box.

## Only the requests you name

A list of hosts says where a box may connect. It does not say what the box may do there. An agent that may reach
`api.github.com` to read an issue may also create a public gist with your source in it, on the same host.

```console
$ cardboard in a1 --request 'GET api.github.com/repos/me/app/*' \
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
  other port, is closed and reported: what goes over it could not be held against a rule.
- **A path that could mean another path is refused,** with 400: one with `..` in it, a backslash, or an encoded dot,
  slash, backslash or percent sign. A server may read `/repos/me/app/../../other` as `/repos/other`, and a rule is
  about what is written.
- **It is read as a `--secret` host is read,** by the same means and with the same limits: a certificate from an
  authority made for the one command, HTTP/1.1, and a program that brings its own list of authorities does not get
  through. See [A value the box uses and never holds](#a-value-the-box-uses-and-never-holds). A host can be
  under rules and have a secret: the value is put into the requests that may be made, and no other is sent.
- **What it does not stop.** A request that may be made can carry anything in its body. A rule that allows `POST`
  to a path allows whatever is posted there. Name the paths an agent needs, and give `POST`, `PUT` and `DELETE`
  only where it has to change something.

## A value the box uses and never holds

A token handed in with `--env` is in the box. Everything the box runs can read it: the agent, what the agent
installs, and what a page it reads talks it into running. Any of them can send it to any host the box may reach.

```console
$ export GH_TOKEN=...                                # in this shell, as it is anyway
$ cardboard in a1 --secret GH_TOKEN@api.github.com,github.com -- agent "Open a pull request for the fix"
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
  so when the command ends, and `/run/authorities.pem` is the list to give such a program.
- **HTTP/1.1.** The requests are read line by line, so the connection is offered in that version alone. A program
  that speaks only HTTP/2 to such a host, as gRPC does, does not get through. A request that could be read in two
  ways (two lengths, a line that servers read differently) is refused, since a second request could hide in it.
- **What it does not stop.** A host that says back what it is sent hands the value to whoever asks it: name a secret
  for the hosts that are its own. And the agent can still do with the token whatever the token allows on those
  hosts. The value cannot leave; what it can do there is the token's own scope.

## What is not there yet

Asking from inside for a host, a value or a higher limit, with the answer given outside. And in
[the record of what a box did](record.md), which has what a command asked for and which values were put in, a
line for each request to a host that is read. Both are stage 4 of [the design](design.md).
