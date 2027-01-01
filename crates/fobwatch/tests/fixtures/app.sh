#!/bin/sh
# Plays the program of an application for the tests of the runner. It is started as
# `app.sh --no-interaction <command> <arguments>`.

[ "$1" = "--no-interaction" ] || exit 99
command=$2
shift 2
[ "$1" = "--" ] && shift

case $command in
    demo:say)
        for word in "$@"; do printf '%s\n' "$word"; done ;;
    demo:report)
        echo "Report: $*" ;;
    demo:clear)
        echo "Cleared." ;;
    demo:long)
        seq -f 'line %g' 1 9000 ;;
    demo:both)
        for number in 1 2 3 4 5 6 7 8 9; do
            echo "out $number"
            echo "err $number" >&2
        done ;;
    demo:exit)
        exit "$1" ;;
    demo:slow)
        echo "ready"
        sleep 30
        echo "never printed" ;;
    demo:stubborn)
        trap 'echo "not now"' TERM
        echo "ready"
        while :; do sleep 0.2; done ;;
    demo:parent)
        # The command itself obeys the order to end. The program that it has started doesn't, and says when it is ready.
        trap 'exit 0' TERM
        sh -c 'trap "" TERM; echo $$; while :; do sleep 0.1; done' &
        while :; do sleep 0.1; done ;;
    demo:killed)
        echo "ready"
        sleep 0.3
        kill -9 $$ ;;
    *)
        echo "unknown: $command"
        exit 98 ;;
esac
