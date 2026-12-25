#!/bin/sh
# Installs or updates PadPilot for the current user.
set -e
cd "$(dirname "$(readlink -f "$0")")"
exec ./padpilot install "$@"
