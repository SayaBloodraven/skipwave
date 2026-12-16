# contributing

Skipwave is maintained here on its own. it started from XaraNext 1.3.0 by
CowboyPilot, which is built on xara 0.1.3 by x0rro, and keeps their MIT license.

bug fixes and improvements to any of it are welcome here.

before sending a change, run what CI runs:

    cargo fmt --all --check
    cargo clippy --locked --workspace --all-targets -- -D warnings
    cargo test --locked --release --workspace

never add VARA's table files to the repository or to test vectors. the keying
tests read them from a directory you supply (see docs/keying.md).
