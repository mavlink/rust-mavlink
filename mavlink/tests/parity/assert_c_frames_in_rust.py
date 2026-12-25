import argparse
from pathlib import Path


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("c", type=Path)
    parser.add_argument("rust", type=Path)
    parser.add_argument("--exact-count", type=int)
    args = parser.parse_args()

    c_frames = args.c.read_text(encoding="ascii").split()
    rust_frames = args.rust.read_text(encoding="ascii").split()
    print(f"C frames: {len(c_frames)}; Rust frames: {len(rust_frames)}")
    if not c_frames:
        raise SystemExit("C parser returned no frames")

    if args.exact_count is not None:
        if len(c_frames) != args.exact_count or len(rust_frames) != args.exact_count:
            raise SystemExit(f"expected {args.exact_count} frames from each parser")
        for index, (c_frame, rust_frame) in enumerate(zip(c_frames, rust_frames), 1):
            if c_frame != rust_frame:
                raise SystemExit(f"frame {index} differs: C={c_frame}, Rust={rust_frame}")
    else:
        remaining = iter(rust_frames)
        for index, frame in enumerate(c_frames, 1):
            if not any(candidate == frame for candidate in remaining):
                raise SystemExit(f"Rust output is missing C frame {index} in order: {frame}")


if __name__ == "__main__":
    main()
