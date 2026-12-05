<div align="center">

<img src="assets/icon.png" width="110" alt="3D Viewer icon">

# 3D Viewer

**A fast, fully offline 3D model viewer and converter for Windows and Linux.**
Open a 3D file the way you open a JPG: double-click, drag and drop, or "Open with".
Then convert it to OBJ, FBX, GLB, STL or PLY for 3ds Max, Maya, Cinema 4D, Blender and more.

[![Release](https://github.com/shaonfl3d/Offline-3D-Viewer/actions/workflows/release.yml/badge.svg)](https://github.com/shaonfl3d/Offline-3D-Viewer/actions/workflows/release.yml)
[![Latest release](https://img.shields.io/github/v/release/shaonfl3d/Offline-3D-Viewer?label=download)](https://github.com/shaonfl3d/Offline-3D-Viewer/releases/latest)
![Platforms](https://img.shields.io/badge/platform-Windows%20%7C%20Linux-4f7cff)
![Offline](https://img.shields.io/badge/works-100%25%20offline-2ea44f)

Developed by **Azizul Haque Shaon**

</div>

<img src="docs/lighting.png" alt="Lighting themes and the light rotation dial, with a textured USDZ model">
<img src="docs/select.png" alt="3D Viewer: click a part in the 3D view to select it">
<img src="docs/convert.png" alt="Export / Convert to OBJ, FBX, GLB, STL or PLY">
<img src="docs/home.png" alt="Home screen">

<details>
<summary>Screenshots of version 3.0</summary>

<img width="1365" height="853" alt="image" src="https://github.com/user-attachments/assets/d1993821-fe80-440e-a13e-24361f5de979" />
<img width="1925" height="1053" alt="3D Viewer with a model open" src="https://github.com/user-attachments/assets/2aa1ae90-c3a4-47d4-b93c-c3537cc8982f" />
<img width="1928" height="1045" alt="Shaders and lighting" src="https://github.com/user-attachments/assets/6d35b816-f57a-44dd-9bce-55419d4f1a5f" />
<img width="1934" height="1055" alt="Mesh list and details" src="https://github.com/user-attachments/assets/65a4f956-929d-4c17-bd5f-4f96783ef6f8" />
<img width="1927" height="1050" alt="Wireframe view" src="https://github.com/user-attachments/assets/01f9f0fa-ed78-47dd-8ec0-64f04db306de" />

</details>

## ⬇️ Download

Get the latest version from the **[Releases page](https://github.com/shaonfl3d/Offline-3D-Viewer/releases/latest)**.

| System | File | How to use |
|---|---|---|
| Windows 10 / 11 (64-bit) | `3DViewer_Setup_x.y.z.exe` | Installer: Start menu entry, desktop shortcut, "Open with" for 3D files |
| Windows 10 / 11 (64-bit) | `3DViewer_portable_x.y.z_windows.zip` | Unzip and run `viewer3d.exe`, nothing to install |
| Linux (64-bit) | `3DViewer_x.y.z_linux_x86_64.tar.gz` | Unpack, then run `./install.sh` (or just `./viewer3d`) |

The app is a single file with everything built in: no internet, no extra runtimes, no account.
It needs a graphics card with OpenGL 3.3, which any PC or laptop from the last ~12 years has.

> Windows may show "Windows protected your PC" the first time, because the app is not code-signed.
> Click **More info → Run anyway**.

## 📂 Supported formats

| Kind | Formats |
|---|---|
| Mesh | `STL` `OBJ` `PLY` `OFF` `GLTF` `GLB` `3MF` `AMF` `DAE` `WRL` `3DS` `BIM` `FBX` |
| USD (Pixar / Apple) | `USD` `USDA` `USDC` `USDZ` |
| CAD | `STEP` / `STP` `IGES` / `IGS` `BREP` / `BRP` `FCSTD` (FreeCAD) |

**Converts to:** `OBJ` `FBX` `GLB` `STL` `PLY`

**Textures** are shown for FBX (embedded or next to the file), OBJ (`.mtl` `map_Kd`), GLB / glTF and USD / USDZ.
Images are found next to the model, in a `textures` (or similar) folder, or inside the file. The Info tab
lists the textures and any that could not be found.

`IFC` and `3DM` are planned. Native `.max`, `.c4d`, `.mb` and `.blend` files are closed formats that only
their own programs can read or write; use OBJ, FBX or GLB to move models between them (see below).

## 🔄 Converter

**Export** (toolbar, `Ctrl + E`) or **Convert a file** on the home screen saves the model in another format:

| Format | Use it for |
|---|---|
| **FBX** | 3ds Max, Maya, Cinema 4D, Unity, Unreal (parts and colours) |
| **OBJ** (+ .mtl) | Every 3D program, incl. ZBrush (parts and colours) |
| **GLB** (glTF) | Blender, web, Unity, Unreal, Windows 3D Viewer (one compact file) |
| **STL** | 3D printing and slicers |
| **PLY** | Scanning tools such as MeshLab (vertex colours) |

Example: a client sends a **STEP** file. Open it here, export **FBX**, and open that in Cinema 4D or 3ds Max.

* Parts keep their names, colours and textures (FBX, OBJ, GLB). OBJ and FBX get the images as PNG files next
  to the model (FBX also embeds them); GLB packs them inside.
* The up axis is converted per format, so the model stands upright after import (CAD files are Z-up,
  FBX / OBJ / GLB are Y-up).
* Units: choose the model's units (mm, cm, m, in). FBX records them and GLB is written in metres, so the
  model arrives at its real size. An extra scale factor is available.
* Export only the visible parts, or all of them.
* Checked by importing the converted files into Blender: all formats open upright, with the right part
  names, colours, triangle counts and size.

## 🌟 Features

* **🎨 Modern interface:** drag-and-drop home screen, Dark and Light themes, Close model to go back home.
* **⚙️ CAD support:** STEP, IGES, BREP and FreeCAD files open directly. A STEP assembly opens with one part per solid.
  Choose the detail level (Draft / Normal / Fine) from the toolbar.
* **🎭 Shaders:**
  * **Standard & Clay:** check raw geometry, form and sculpting detail.
  * **Toon:** cel-shaded look for stylised previews.
  * **Matcap:** 6 built-in matcaps (Clay, Chrome, Gold, Red ceramic, Jade, Pearl), or load your own image.
  * **Normals** and **Unlit:** inspect surface orientation and flat colour.
  * **Solid, Solid + edges and Wireframe** views to check topology and density.
* **🖼️ Textures:** models show their textures (FBX, OBJ, GLB / glTF, USD / USDZ). Turn them off with `T`
  or the image button in the toolbar.
* **💡 Lighting tab:** 9 lighting themes with live previews (Studio, Daylight, Sunset, Night, Soft box,
  Dramatic, Warm room, Cool steel, Neutral grey), a **light rotation dial** (around = direction, towards the
  centre = higher), intensity, ambient and colour. **Save / Load** your settings to a file.
  Hold `Shift + left-drag` in the view to rotate the light around the model.
* **🗂️ Right panel tabs:** Info (model, selected part, file, materials, textures), Lighting and Shading.
* **🌳 Parts list:** search, show, hide and select each part of a model or assembly.
* **🖱️ Click to select:** click a part in the 3D view; it is highlighted, picked in the parts list and its
  details are shown. Click empty space to deselect.
* **📊 Model details:** vertices, triangles, size X / Y / Z, volume, surface area, file size, load time and materials,
  for the whole model or for the selected part.
* **🖼️ Presentation:** custom background colour and one-click **Save image** (PNG).
* **🔄 Z-up button** in the toolbar (`Z`) for models exported from Z-up software.

## 🛠️ Controls

| Action | Input |
|---|---|
| Select a part | Click it in the 3D view |
| Orbit | Left-drag |
| Rotate light | Shift + left-drag |
| Pan | Right-drag or middle-drag |
| Zoom | Mouse wheel |
| Fit to view | `F` or double-click |
| Solid / edges / wireframe | `W` |
| Z-up model on / off | `Z` |
| Textures on / off | `T` |
| Open file | `Ctrl + O` |
| Export / convert | `Ctrl + E` |
| Close model | `Esc` or `Ctrl + W` |

## 🧑‍💻 Build from source

You need [Rust](https://rustup.rs) and, for CAD support, [CMake](https://cmake.org).

**Windows** (also needs Visual Studio Build Tools with "Desktop development with C++"):

    cargo build --release                  # mesh formats only, quick
    cargo build --release --features cad   # adds STEP / IGES / BREP / FCStd

The app is `target\release\viewer3d.exe`. The first CAD build compiles OpenCASCADE into
`target\OCCT`, which takes 30 to 90 minutes; later builds reuse it (`cargo clean` deletes it).
To make the installer, open `packaging\windows\installer.iss` in [Inno Setup](https://jrsoftware.org/isinfo.php) and press F9.

**Linux** (Debian / Ubuntu):

    sudo apt install cmake g++
    cargo build --release --features cad           # OpenCASCADE built from source
    cargo build --release --features cad-system    # or use the distro's OpenCASCADE 7.6+
    packaging/linux/make-package.sh target/release/viewer3d 3DViewer_linux_x86_64

**Tests:** `cargo test --features cad` reads the sample STEP / IGES / BREP files in `cad-sys/tests/data`.

### Releases

`.github/workflows/release.yml` builds the Windows installer, the portable zip and the Linux
package on GitHub's servers. Push a tag such as `v1.0.1` and the files appear in a draft release.

## 📄 Licences

3D Viewer's own code is licensed under the [MIT License](LICENSE).

USD files are read with [openusd](https://github.com/mxpv/openusd) (MIT), a pure-Rust USD library.

The CAD support uses [Open CASCADE Technology](https://dev.opencascade.org) 7.8.1, licensed under the
GNU LGPL 2.1 with an additional exception (<https://dev.opencascade.org/resources/licensing>).
It is built from its unmodified source (the `occt-sys` crate) and linked into the app; this repository
contains everything needed to rebuild and relink it. The small C++ bridge to it lives in `cad-sys/`.
