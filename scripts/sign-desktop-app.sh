#!/bin/bash
set -euo pipefail

app=$1
sign=(codesign --force --sign "$2" --keychain "$3" --options runtime --timestamp)
"${sign[@]}" "$app/Contents/MacOS/relay"
"${sign[@]}" --entitlements "$4" "$app"
