#!/bin/sh
# java.sh <folder> <java> <loopback.dylib> [arguments...]: Java where it hears and reaches this computer alone, sees no USB, and writes
# nowhere but in the folder. What listens on every address listens on 127.0.0.1 instead (loopback.c), so macOS asks nobody anything.
RUN=$1 JAVA=$2 LIB=$3; shift 3
exec /usr/bin/sandbox-exec -p "(version 1)
(allow default)
(deny network*)
(allow network* (local ip \"localhost:*\"))
(allow network-outbound (remote ip \"localhost:*\"))
(allow network* (subpath \"$RUN\"))
(deny iokit-open*)
(deny file-write* (subpath \"/Users\"))
(allow file-write* (subpath \"$RUN\"))
(deny file-read* (subpath \"$HOME_OF_PERSON/Library\"))" /bin/sh -c 'export DYLD_INSERT_LIBRARIES="$1"; shift; exec "$@"' cage "$LIB" "$JAVA" "$@"
