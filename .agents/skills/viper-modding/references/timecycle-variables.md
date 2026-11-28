# GTA VI Timecycle Modifier Variables Reference

Verified against GTA VI (`1.0.2.1`) `common.rpf` (49 `timecycle_modifier_data` and 27 `timecycle_keyframe_data` XML files).

> **Important:** Unknown XML tag names are silently ignored by the game's timecycle loader. **Do not guess GTA V tag names** — e.g., `postfx_vignetting_intensity` and `postfx_dof_blur_near/mid/far` do **not** exist in GTA VI.

---

## XML Structure

```xml
<?xml version="1.0" encoding="UTF-8"?>

<timecycle_modifier_data version="1.000000">
  <modifier
    name="mymod_unique_name"
    description=""
    groupApplyTag="final"
    localApplyIndex="0"
    userFlags="0"
  >
    <variable_name>value 0.000000</variable_name>
  </modifier>
</timecycle_modifier_data>
```

- **`name`**: Must be unique to your mod (unloading a `DataFile` removes every modifier name listed in the file, even built-in ones).
- **`groupApplyTag`**: Use `"final"` (used by the game's own post-FX filters, `Cheat_Code_*`, and `Render_Booth_Calibration`) or `"animpostfx"` (used by `mods/examples/filters` and equipment/status FX).
- **`localApplyIndex="0"`**, **`userFlags="0"`**: Standard defaults.
- **Two-float pairs (`a b`)**: Every variable element contains two space-separated floats. `a` is the target value; `b` is `0.000000` for ~88% of entries (standard override). Always format as `0.000000 0.000000` unless you specifically need a non-zero second value.
- **Loading & applying in Rust**:
  ```rust
  let file = g.load_data_bytes(DataFileKind::TimecycleModifiers, "my_filters.xml", XML_BYTES)?;
  g.set_timecycle_modifier("mymod_unique_name")?;
  g.set_timecycle_modifier_strength(1.0)?; // optional, default is 1.0
  // To restore game default:
  g.clear_timecycle_modifier();
  ```

---

## Disabling Vignette & Depth of Field (Ready-to-Use XML)

```xml
<?xml version="1.0" encoding="UTF-8"?>

<timecycle_modifier_data version="1.000000">
  <!-- Vignette off only -->
  <modifier name="mymod_no_vignette" description="" groupApplyTag="final" localApplyIndex="0" userFlags="0">
    <postfx_vignette_intensity>0.000000 0.000000</postfx_vignette_intensity>
  </modifier>

  <!-- Depth of Field suppressed only -->
  <modifier name="mymod_no_dof" description="" groupApplyTag="final" localApplyIndex="0" userFlags="0">
    <postfx_dof_override_fnumber_blend>1.000000 0.000000</postfx_dof_override_fnumber_blend>
    <postfx_dof_fnumber>64.000000 0.000000</postfx_dof_fnumber>
    <postfx_dof_max_plane_coc>0.000000 0.000000</postfx_dof_max_plane_coc>
    <postfx_dof_max_plane_start_dist>0.000000 0.000000</postfx_dof_max_plane_start_dist>
    <postfx_dof_max_plane_end_dist>10000.000000 0.000000</postfx_dof_max_plane_end_dist>
    <postfx_ptfx_dof>0.000000 0.000000</postfx_ptfx_dof>
  </modifier>

  <!-- Both vignette and DoF off -->
  <modifier name="mymod_no_dof_vignette" description="" groupApplyTag="final" localApplyIndex="0" userFlags="0">
    <postfx_vignette_intensity>0.000000 0.000000</postfx_vignette_intensity>
    <postfx_dof_override_fnumber_blend>1.000000 0.000000</postfx_dof_override_fnumber_blend>
    <postfx_dof_fnumber>64.000000 0.000000</postfx_dof_fnumber>
    <postfx_dof_max_plane_coc>0.000000 0.000000</postfx_dof_max_plane_coc>
    <postfx_dof_max_plane_start_dist>0.000000 0.000000</postfx_dof_max_plane_start_dist>
    <postfx_dof_max_plane_end_dist>10000.000000 0.000000</postfx_dof_max_plane_end_dist>
    <postfx_ptfx_dof>0.000000 0.000000</postfx_ptfx_dof>
  </modifier>
</timecycle_modifier_data>
```

### How GTA VI's DoF works (Caveat)

GTA VI has **no single boolean `postfx_dof_enable` variable**. Its DoF is a physical camera lens model controlled by aperture (`postfx_dof_fnumber`), focal length (`postfx_dof_focal_length`), and focus distance (`postfx_dof_focus_distance`), each gated by an explicit `postfx_dof_override_*_blend` weight (`0.0` = camera decides, `1.0` = timecycle overrides camera).

- Without `postfx_dof_override_fnumber_blend` set to `1.0`, `postfx_dof_fnumber` is ignored during gameplay!
- A **higher** `postfx_dof_fnumber` (e.g. `64.0`, vs default `8.0` or bokeh `1.0`–`4.0`) narrows the aperture toward a pinhole, making the circle of confusion vanish.
- Setting `postfx_dof_max_plane_coc` to `0.0` (with `start_dist = 0.0`, `end_dist = 10000.0`) caps maximum circle-of-confusion blur, and `postfx_ptfx_dof = 0.0` disables DoF on particles.

---

## Verified Variable Reference

### Vignette (`postfx_vignette_*`)
| Tag | Keyframe range | Notes |
|---|---|---|
| `postfx_vignette_intensity` | `0.0 .. 1.0` | `0.0` disables vignette completely (used in `Render_Booth_Calibration`, `render_booth_ped`). |
| `postfx_vignette_inner_radius` | `0.2 .. 1.0` | Inner falloff radius. |
| `postfx_vignette_outer_radius` | `1.0 .. 2.0` | Outer falloff radius (modifiers up to `3.0`). |
| `postfx_vignette_axis_scale_x` | `1.0` | Horizontal aspect scale. |
| `postfx_vignette_axis_scale_y` | `1.0` | Vertical aspect scale. |
| `postfx_vignette_tint_r` / `_g` / `_b` | `0.0 .. 1.0` | Vignette tint color (`0 0 0` = black). |
| `postfx_vignette_bloom_intensity` | `0.0` | Bloom contribution inside vignette. |

### Depth of Field (`postfx_dof_*` & `postfx_ptfx_dof`)
| Tag | Keyframe default | Notes |
|---|---|---|
| `postfx_dof_fnumber` | `8.0` | Aperture f-stop. Lower (`1.0`–`4.0`) = strong blur/bokeh; high (`32.0`–`64.0`) = sharp everywhere. |
| `postfx_dof_focal_length` | `36.0` | Lens focal length in mm (modifiers `12.0`–`300.0`). |
| `postfx_dof_focus_distance` | `100.0` | Focus plane distance in metres. |
| `postfx_dof_focus_distance_bias` | — | Focus distance offset. |
| `postfx_dof_override_fnumber_blend` | `0.0` | `1.0` required for `postfx_dof_fnumber` to override the camera. |
| `postfx_dof_override_focal_length_blend` | `0.0` | `1.0` required for `postfx_dof_focal_length` to override the camera. |
| `postfx_dof_override_focus_distance_blend` | `0.0` | `1.0` required for `postfx_dof_focus_distance` to override the camera. |
| `postfx_dof_max_plane_coc` | — | Max Circle of Confusion blur radius in pixels (`0.0` = no blur; sniper scope uses `5.0`–`24.0`). |
| `postfx_dof_max_plane_start_dist` | — | Distance where `max_plane_coc` begins. |
| `postfx_dof_max_plane_end_dist` | — | Distance where `max_plane_coc` reaches full value. |
| `postfx_ptfx_dof` | `1.0` | Particle DoF (`0.0` disables DoF on particles). |

### Exposure & Tonemapping (`postfx_exposure*`, `postfx_local_exposure*`, `postfx_contrast*`)
| Tag | Keyframe range | Notes |
|---|---|---|
| `postfx_exposure` | `0.0` | EV exposure offset (`-7.0` .. `+32.0`; e.g. `-0.75` darker, `+1.0` brighter). |
| `postfx_exposure_tweak` | `0.0` | Secondary EV tweak (`-3.0` .. `+4.0`). |
| `postfx_exposure_min` / `postfx_exposure_max` | `-32.0 .. 32.0` | Auto-exposure clamp bounds. |
| `postfx_contrast_amount` | `1.0` | Global contrast multiplier. |
| `postfx_local_exposure_enabled` | `1.0` | `0.0` disables local exposure. |
| `postfx_local_exposure_dt_contrast` | — | Local exposure detail contrast (e.g. `1.5` for punchy noir). |
| `postfx_local_exposure_hl_contrast` / `_sh_contrast` | — | Highlights / shadows local contrast. |

### Color, Saturation & White Balance
| Tag | Keyframe range | Notes |
|---|---|---|
| `postfx_desaturation` | `0.5 .. 1.0` | `0.0` = full color, `1.0` = grayscale (noir). |
| `postfx_vibrancy_amount` | — | Color vibrancy boost. |
| `postfx_color_grading_enabled` | `1.0` | `0.0` disables LUT/color grading. |
| `postfx_white_balance_enabled` | `0.0` | `1.0` enables white balance override. |
| `postfx_white_balance_dst_color_temp` | `6500.0` | Target color temperature in Kelvin (`2500`–`8000`). |

### Bloom, Lens Flares, Grain, Chromatic Aberration, Lens Distortion & Motion Blur
| Tag | Keyframe range | Notes |
|---|---|---|
| `postfx_intensity_bloom` | `0.0 .. 2.88` | `0.0` disables bloom. |
| `postfx_lens_flares_intensity` | `1.0` | `0.0` disables lens flares. |
| `postfx_noise` | `0.0 .. 0.5` | Film grain intensity (`0.0` disables grain). |
| `postfx_noise_size` | `0.1 .. 1.0` | Film grain texel scale. |
| `chrom_aberration_coeff` | `-0.054 .. 0.0` | Primary chromatic aberration (`0.0` disables). |
| `chrom_aberration_coeff2` | `-0.054 .. 0.0` | Secondary chromatic aberration (`0.0` disables). |
| `lens_dist_coeff` | `-0.24 .. 0.0` | Lens barrel/pincushion distortion (`0.0` disables). |
| `lens_dist_cube_coeff` | `-0.51 .. 0.0` | Cubic lens distortion (`0.0` disables). |
| `postfx_motionblurlength` | `0.0` | Timecycle motion blur length (`0.0` = off). |
| `postfx_motionblur_strength_scale` | — | Motion blur strength multiplier. |
