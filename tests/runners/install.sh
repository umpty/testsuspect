#!/usr/bin/env bash
# Installs the test runners into target/runners, for the tests against the real thing.
# A runner whose language is not on the machine is left out, and its tests say so.
set -euo pipefail

cd "$(dirname "$0")"
here=$PWD
place=${CARGO_TARGET_DIR:-$here/../../target}/runners
mkdir -p "$place"
place=$(cd "$place" && pwd)

# Runs the function of a runner unless it was installed from the same files.
runner() {
  local name=$1 language=$2 stamp
  shift 2
  stamp=$(cat "$@" install.sh | cksum)
  if ! command -v "$language" > /dev/null; then
    echo "$name: $language is not installed, so its tests are left out"
    return
  fi
  if [ "$(cat "$place/$name/installed" 2> /dev/null)" = "$stamp" ]; then
    return
  fi
  echo "$name: installing"
  rm -rf "${place:?}/$name"
  mkdir -p "$place/$name"
  "$name"
  echo "$stamp" > "$place/$name/installed"
}

python() {
  python3 -m venv "$place/python"
  "$place/python/bin/pip" install --quiet --disable-pip-version-check --require-hashes --only-binary :all: --requirement python/requirements.txt
  for version in 9.0 9.1; do
    "$place/python/bin/pip" install --quiet --disable-pip-version-check --require-hashes --only-binary :all: --no-deps \
      --target "$place/python/pytest-$version" --requirement "python/pytest-$version.txt"
  done
}

js() {
  cp js/package.json js/package-lock.json "$place/js"
  npm ci --prefix "$place/js" --ignore-scripts --no-audit --no-fund --loglevel error
}

php() {
  cp php/composer.json php/composer.lock "$place/php"
  composer install --working-dir "$place/php" --no-interaction --quiet
}

ruby() {
  gem install --quiet --no-document --install-dir "$place/ruby" --ignore-dependencies \
    rspec:3.13.2 rspec-core:3.13.7 rspec-expectations:3.13.6 rspec-mocks:3.13.9 rspec-support:3.13.8 diff-lcs:1.6.2
}

nextest() {
  local version=0.9.154 target sum
  case "$(uname -s)-$(uname -m)" in
    Linux-x86_64) target=x86_64-unknown-linux-gnu sum=4168dffaa1d41dd9490c7027e4f59fe654d0a139cebcc96bf418d42c7c4b0e31 ;;
    Linux-aarch64) target=aarch64-unknown-linux-gnu sum=991bd6d0abb41769429936b95e3ae3f925e61a6098cc205d73aca3b1bffabe80 ;;
    Darwin-*) target=universal-apple-darwin sum=0418664e66de28e13d9e2cf8c3e0db947b2f59c6d5133c593538aef4e23f4ca8 ;;
    *) return 1 ;;
  esac
  curl -fsSL -o "$place/nextest/archive" "https://github.com/nextest-rs/nextest/releases/download/cargo-nextest-$version/cargo-nextest-$version-$target.tar.gz"
  echo "$sum  $place/nextest/archive" | shasum -a 256 --check --status
  tar -xzf "$place/nextest/archive" -C "$place/nextest"
}

runner python python3 python/*.txt
runner js npm js/package-lock.json
runner php composer php/composer.lock
runner ruby gem
runner nextest curl
