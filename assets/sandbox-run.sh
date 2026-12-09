#!/bin/sh
# Written by gerdr, again at each start of the sandbox: edits don't last.
# Runs a command inside the sandbox of feature SLUG. `sandbox-run --help` says how.
slug=__SLUG__
project=__PROJECT__
gerdr=__GERDR__
here=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd) || exit 1
holder="$here/sandbox/holder"
me=sandbox-run

say() { printf '%s\n' "$*" >&2; }

# Load the holder file: true when the sandbox it names runs on this machine.
running() {
    [ -r "$holder" ] || return 1
    . "$holder" || return 1
    [ -r "/proc/$PID/stat" ] || return 1
    # Field 22, start time, counted past the command's name, which may hold spaces.
    now=$(sed 's/^.*) //' "/proc/$PID/stat" | cut -d' ' -f20)
    [ "$now" = "$START" ]
}

not_running() {
    say "$me: the sandbox of $slug isn't running on this machine"
    say "Start it with $me start, or Start sandbox on the feature's page. If it runs on another machine, run $me there."
    exit 1
}

stack_names() { printf '%s\n' "$STACKS" | cut -d'|' -f1 | grep . | tr '\n' ' '; }
services() { printf '%s\n' "$STACKS" | cut -d'|' -f5 | grep . | tr '\n' ' '; }

usage() {
    if running; then
        since=$(date -d "@$STARTED" '+%Y-%m-%d %H:%M' 2>/dev/null || printf '%s' "$STARTED")
        echo "The sandbox of $slug is running, since $since."
    else
        echo "The sandbox of $slug isn't running on this machine."
    fi
    cat <<EOF

Usage:
  $me start                 start the sandbox, and wait until it runs
  $me restart               restart it, as code changes need: the app doesn't reload
  $me                       a shell inside the sandbox
  $me <command> [args...]   run a command inside the sandbox
  $me compose [<stack>] <exec|logs|ps|cp|top|port> [args...]
                            reach the sandbox's containers
  $me -- <command>          run a command named like an option, or "compose"
  $me -h, --help            this help

A command inside sees the sandbox's network: its copies of the services, on the
ports main's use, and its environment variables. It runs in the folder you are
in, with your environment. Files are the same as outside.

Examples:
  $me python manage.py shell
  $me npx cypress run
  $me compose exec web python manage.py dbshell
  $me compose logs -f worker
EOF
    if [ -n "${STACKS-}" ]; then
        echo
        echo "Stacks: $(stack_names)"
        echo "Services: $(services)"
    fi
    echo
    echo "Stop and Reset data... are on the feature's page."
}

compose() {
    count=$(printf '%s\n' "$STACKS" | grep -c .)
    line=
    if [ -n "${1-}" ]; then
        line=$(printf '%s\n' "$STACKS" | awk -F'|' -v s="$1" '$1 == s { print; exit }')
    fi
    if [ -n "$line" ]; then
        shift
    elif [ "$count" = 1 ]; then
        line=$STACKS
    elif [ "$count" = 0 ]; then
        say "$me: the sandbox of $slug has no containers"
        exit 1
    else
        say "$me: the sandbox has several stacks: say which, as $me compose <stack> $*"
        say "Stacks: $(stack_names)"
        exit 2
    fi
    case "${1-}" in
    exec | logs | ps | cp | top | port) ;;
    "")
        say "$me: say what to do: $me compose [<stack>] <exec|logs|ps|cp|top|port> ..."
        exit 2
        ;;
    *)
        say "$me: compose $1 isn't run here: it would change the sandbox under gerdr"
        say "Use $me restart, or Stop or Reset data... on the feature's page."
        exit 2
        ;;
    esac
    program=$(printf '%s' "$line" | cut -d'|' -f2)
    name=$(printf '%s' "$line" | cut -d'|' -f3)
    file=$(printf '%s' "$line" | cut -d'|' -f4)
    exec "$program" compose -p "$name" -f "$file" "$@"
}

banner() {
    echo "Sandbox of $slug: commands here see its network, its copies of the services and its environment."
    if [ -n "${PAGES-}" ]; then
        printf '%s\n' "$PAGES" | grep . | while IFS='|' read -r page url; do
            echo "  $page: $url"
        done
    fi
    if [ -n "${STACKS-}" ]; then
        echo "Containers: $me compose exec <service> <command> (services: $(services | sed 's/ $//'))"
    fi
    echo "This shell ends when the sandbox stops. $me --help for more."
}

escaped=
case "${1-}" in
-h | --help)
    usage
    exit 0
    ;;
--)
    shift
    escaped=1
    ;;
esac

inside=
if [ -n "${GERDR_SANDBOX-}" ]; then
    if [ "$GERDR_SANDBOX" != "$slug" ]; then
        say "$me: this shell is inside the sandbox of $GERDR_SANDBOX, not of $slug"
        exit 1
    fi
    inside=1
fi

# Asked of gerdr, which alone starts and stops the sandbox.
if [ -z "$escaped" ]; then
    case "${1-}" in
    start | restart)
        if [ ! -x "$gerdr" ]; then
            say "$me: no gerdr on this machine to ask: start it from gerdr's feature page"
            exit 1
        fi
        exec "$gerdr" sandbox-ask "$1" "$project" "$slug"
        ;;
    esac
fi

running || not_running

if [ -z "$escaped" ] && [ "${1-}" = compose ]; then
    shift
    compose "$@"
fi

if [ $# = 0 ]; then
    banner
    set -- "${SHELL:-sh}"
fi
if [ -n "$inside" ]; then
    exec "$@"
fi
eval "exec nsenter --user --net --preserve-credentials -t \"\$PID\" -- env $ENV_ARGS PATH=\"\$here:\$PATH\" \"\$@\""
