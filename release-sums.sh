#!/bin/sh
# Usage: sh release-sums.sh file1 file2 ... > SHA256SUMS   (attach the result to the GitHub release)
sha256sum "$@"
