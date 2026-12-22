# plugin-disk-common

plugin-disk-common is the interface that every backend of buildc's `disk` plugin receives. A backend program depends on this crate alone. The crate reads the `disk` plugin's options from buildc's first line and re-exports the plugin protocol from [buildc-plugin](https://github.com/buildc-org/common/tree/main/buildc-plugin).

The `disk` plugin's manifest lives in the [buildc library](https://github.com/buildc-org/library/tree/main/plugins/disk).

## Using it

A backend pins the crate by commit:

    plugin-disk-common = { git = "https://github.com/buildc-org/plugin-disk-common", rev = "<sha>" }

No version is published. A change here is a commit and a pin bump in each backend.

## Working on it

    ./lint.sh          formatting, the dependency policy, clippy and the tests
    ./lint.sh --fix    format
