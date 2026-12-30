# ***
#
# Hyphos
#
# SPDX-License-Identifier: Apache-2.0
#
# ***
"""Sign SHA256SUMS With The minisign Key In STKR_SIGNING_KEY"""

# === Imports === #

# Standard Library Imports
import os
import re
from pathlib import Path

# Third Party Imports
# Local Imports
from .. import policy, temporary
from . import layout

# Type Checking Imports

# === Public Exports === #

# === Constants === #

# The Secret Holds Only The Key Line Of A minisign Secret Key File Without A Password.
SECRET = "STKR_SIGNING_KEY"
# An Ed25519 Key Starts With RW, An SLH-DSA Key With U0.
PUBLIC_KEY = r"(?:RW|U0)[A-Za-z0-9+/]{54}"

# === Types === #

# === Classes === #

# === Public Functions === #


def public_key(settings: dict) -> str | None:
    """The Declared minisign Public Key; Releases Ship Unsigned Until There Is One."""
    key = settings.get("signing_public_key")
    if key is not None and (not isinstance(key, str) or re.fullmatch(PUBLIC_KEY, key) is None):
        raise policy.ToolError("release.signing_public_key must be the key line of a minisign public key file")
    return key


def check(directory: Path, settings: dict) -> None:
    """Prove Before Anything Is Tagged That The Stored Key Belongs To The Declared Public Key."""
    if (pair := _pair(settings)) is None:
        return
    with temporary.directory() as root:
        (root / layout.SUMS).write_text("signing key check\n", encoding="utf-8")
        _minisign(directory, root, *pair, f"{settings['product']} signing key check")
    print("the signing key belongs to release.signing_public_key")


def sign(directory: Path, settings: dict) -> None:
    """Sign The Staged SHA256SUMS With The Stored Key And Add The Signature To The Uploads."""
    if (pair := _pair(settings)) is not None:
        _sign(directory, settings, *pair)


def rehearse(directory: Path, settings: dict) -> None:
    """Sign The Staged SHA256SUMS With A Throwaway Key."""
    with temporary.directory() as scratch:
        secret, public = scratch / "rehearsal.key", scratch / "rehearsal.pub"
        policy.execute(directory, ["minisign", "-G", "-W", "-s", str(secret), "-p", str(public)], capture=True)
        keys = [path.read_text(encoding="utf-8").splitlines()[1] for path in (secret, public)]
    _sign(directory, settings, *keys)


def verify(directory: Path, settings: dict, root: Path) -> None:
    """Check SHA256SUMS In One Directory Against The Declared Public Key."""
    if (key := public_key(settings)) is not None:
        _verify(directory, key, root)


# === Private Functions === #


def _pair(settings: dict) -> tuple[str, str] | None:
    """The Stored Secret Key And The Declared Public Key, Or Nothing When No Key Is Declared."""
    key = public_key(settings)
    if key is None:
        print("release.signing_public_key declares no key; releases ship unsigned")
        return None
    secret = os.environ.get(SECRET)
    if not secret:
        raise policy.ToolError(f"release.signing_public_key is declared, but the {SECRET} secret is missing")
    return secret, key


def _sign(directory: Path, settings: dict, secret: str, key: str) -> None:
    shared = directory / layout.ASSETS / layout.SHARED
    _minisign(directory, shared, secret, key, f"{settings['product']} {layout.version(directory)}")
    layout.append(directory, shared / layout.SIGNATURE)
    print(f"{layout.SUMS} signed and verified")


def _minisign(directory: Path, root: Path, secret: str, key: str, comment: str) -> None:
    """Sign SHA256SUMS In One Directory, Then Check The Signature Against The Public Key."""
    with temporary.directory() as scratch:
        source = scratch / "signing.key"
        source.touch(mode=0o600)
        source.write_text(f"untrusted comment: minisign secret key\n{secret.strip()}\n", encoding="utf-8", newline="\n")
        sums, signature = str(root / layout.SUMS), str(root / layout.SIGNATURE)
        policy.execute(directory, ["minisign", "-S", "-W", "-q", "-s", str(source), "-m", sums, "-x", signature, "-t", comment])
    _verify(directory, key, root)


def _verify(directory: Path, key: str, root: Path) -> None:
    if not (root / layout.SIGNATURE).is_file():
        raise policy.ToolError(f"{layout.SIGNATURE} is missing")
    policy.execute(directory, ["minisign", "-V", "-q", "-P", key, "-m", str(root / layout.SUMS), "-x", str(root / layout.SIGNATURE)])


# === Entry Point === #
