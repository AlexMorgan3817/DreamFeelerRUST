# DreamFeeler RUST

Rust backend for DreamFeeler webapp for testing and interpreting one-file programs for DreamMaker Language.

```cpp
MAIN
	var/list/L = list(1, 2, 3)
	L += list(123, 345)
	LOG << enc(L)
	L += 456
	LOG << enc(L)
	L += list(list(678, 590))
	LOG << enc(L)
```

![alt text](.github/New.png)

## Django project (legacy)

Originally this project was written on Django. It was migrated to fastapi and now to RUST backend for a study purpose.

## Installation

```bash
git clone https://github.com/AlexMorgan3817/DreamFeelerRUST.git
cd DreamFeelerRUST
git submodule update --init --recursive
```

### Usage
<!--TODO: Embed frontend in DreamFeeler.exe-->
```bash
cargo run --release
```
