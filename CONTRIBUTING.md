# contributing

XaraNext is a standalone project. it started from xara 0.1.3 by x0rro and
keeps that history and its MIT license, but it is maintained here on its own:
the modem, the waveform keying support (the 2027 keying of VARA HF 4.9.1 and
named keyings), the docs and the tests.

bug fixes and improvements to any of it are welcome here.

before sending a change, run what CI runs:

    cargo fmt --all --check
    cargo clippy --locked --workspace --all-targets -- -D warnings
    cargo test --locked --release --workspace

never add VARA's table files to the repository or to test vectors. the keying
tests read them from a directory you supply (see docs/keying.md).
