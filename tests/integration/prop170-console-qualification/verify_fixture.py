"""Keep the isolated qualification graph subordinate to the workspace lock."""
import json
from pathlib import Path
import subprocess
import tomllib

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]


def manifest(path):
    return tomllib.loads(path.read_text(encoding="utf-8"))


def identities(path):
    return {
        (p["name"], p["version"], p.get("source"), p.get("checksum"))
        for p in manifest(path)["package"]
    }


def main():
    fixture = manifest(HERE / "Cargo.toml")
    assert fixture["package"]["publish"] is False
    assert set(fixture) == {"package", "workspace", "dev-dependencies"}
    assert fixture["workspace"] == {}
    assert not any(
        d.get("git") for d in fixture["dev-dependencies"].values()
        if isinstance(d, dict)
    )
    expected_paths = {
        "i2pr-i2pcontrol", "i2pr-i2pcontrol-client", "i2pr-daemon",
        "i2pr-runtime", "i2pr-core",
    }
    actual_paths = {
        name: dep["path"]
        for name, dep in fixture["dev-dependencies"].items()
        if isinstance(dep, dict) and "path" in dep
    }
    assert actual_paths == {
        name: f"../../../crates/{name}" for name in expected_paths
    }
    workspace = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--locked", "--no-deps", "--format-version", "1"],
        cwd=ROOT, text=True,
    ))
    assert str(HERE / "Cargo.toml") not in {
        p["manifest_path"] for p in workspace["packages"]
    }
    root_lock = identities(ROOT / "Cargo.lock")
    fixture_lock = identities(HERE / "Cargo.lock")
    crates_io = "registry+https://github.com/rust-lang/crates.io-index"
    permitted_extra = {
        ("i2pr-prop170-console-qualification", "0.0.0", None, None),
        ("try-lock", "0.2.5", crates_io,
         "e421abadd41a4225275504ea4d6566923418b7f05506fbc9c0fe86ba7396114b"),
        ("want", "0.3.2", crates_io,
         "ec4cdd0dd910afe868b7ef477227d8d538b46b3075031afee8a9f2acb0a2ed0b"),
    }
    assert fixture_lock - root_lock <= permitted_extra, (
        f"unexpected fixture lock identities: {fixture_lock - root_lock - permitted_extra}"
    )
    assert (HERE / "src/lib.rs").read_text(encoding="utf-8").count("#![cfg(test)]") == 1
    print(f"{len(fixture_lock & root_lock)} workspace lock identities; "
          f"{len(fixture_lock - root_lock - {('i2pr-prop170-console-qualification', '0.0.0', None, None)})} extra transitive client identities")


if __name__ == "__main__":
    main()
