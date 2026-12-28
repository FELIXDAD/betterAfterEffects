#!/bin/bash
# Stands in for a C compiler and an archiver where Rust code is only checked for
# another system (docs/spec/ci.md): whatever file it is asked for is made, and is
# empty. Nothing is compiled, nothing can be linked with it.
empty() {
  [ -n "$1" ] || return 0
  mkdir -p "$(dirname "$1")" 2>/dev/null
  case $1 in
    *.lib | *.a) printf '!<arch>\n' > "$1" ;;
    *) : > "$1" ;;
  esac
}
before=
for arg in "$@"; do
  case $before in
    -o | /Fo | -Fo)
      empty "$arg"
      before=
      continue
      ;;
  esac
  case $arg in
    -o | /Fo | -Fo)
      before=$arg
      continue
      ;;
    /Fo* | -Fo*) empty "${arg:3}" ;;
    /out:* | -out:* | /OUT:* | -OUT:*) empty "${arg:5}" ;;
    *.lib | *.a) [ -e "$arg" ] || empty "$arg" ;;
  esac
  before=
done
exit 0
