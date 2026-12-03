"""Keep the Python and Rust sides of a probe on the same text layout engine.

Pillow lays text out with Raqm when it has it (Linux / macOS wheels) and with its basic
layout otherwise (Windows wheels lack FriBiDi). songcut picks the same per platform
(`songcut_render::text::pillow_has_raqm`). SONGCUT_TEXT_LAYOUT=basic makes Pillow use the
basic layout here too, so the Windows behaviour can be checked on Linux; the probe's Rust
side reads the same variable.
"""
import os

from PIL import ImageFont, features

if os.environ.get("SONGCUT_TEXT_LAYOUT") == "basic":
    ImageFont.core.HAVE_RAQM = False
elif os.environ.get("SONGCUT_TEXT_LAYOUT") == "raqm" and not features.check("raqm"):
    raise SystemExit("SONGCUT_TEXT_LAYOUT=raqm but this Pillow has no Raqm")
# The probes compare with 存档1 byte for byte, so songcut writes 存档1's exact ASS / commands.
os.environ["SONGCUT_LEGACY"] = "1"
# Tell the Rust probe what Pillow actually does here.
os.environ["SONGCUT_TEXT_LAYOUT"] = "raqm" if ImageFont.core.HAVE_RAQM else "basic"
print(f"text layout: {os.environ['SONGCUT_TEXT_LAYOUT']}")
