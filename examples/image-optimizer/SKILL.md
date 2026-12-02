---
name: image-optimizer
description: Deterministically inspect, resize, optimize, and validate images in a directory with optional agent quality assessment.
license: Apache-2.0
---

# Image Optimizer
Execute this skill with `skillvm run ./examples/image-optimizer --input directory=./assets --allow-read ./assets --allow-write ./assets`.
When `skillvm` exits with code `2`, inspect `staged_preview_paths` and the reported metrics, then resume via `skillvm resume <run_id> --response -`.
