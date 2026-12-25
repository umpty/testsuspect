<img src=".github/logo.svg" width="72" height="72" alt="">

# testsuspect

Finds which test makes another test fail, and tells a real order dependency from plain randomness.

Not released yet.

## Install and update

Linux and macOS:

```sh
curl -fsSL https://raw.githubusercontent.com/umpty/install/main/install.sh | sh -s -- testsuspect
```

Windows:

```powershell
& ([scriptblock]::Create((irm https://raw.githubusercontent.com/umpty/install/main/install.ps1))) -Name testsuspect
```

Run the same command again to update. With Homebrew: `brew install umpty/tap/testsuspect` and `brew upgrade`.

## Usage

```sh
testsuspect
```

## Development

```sh
make check
```

See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

[MIT](LICENSE)
