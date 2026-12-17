# S-1b: why the 50-box stack collapsed, and what Rapier can do

Spike code: `crates/gradiance-s1/examples/s1b.rs` (`cargo run -p gradiance-s1 --release --example s1b [q1..q5|all]`).
Rapier 0.36.1 is **f32**; default `IntegrationParameters` are `num_solver_iterations = 4`, `num_internal_pgs_iterations = 1`, contact softness 30 Hz (60 Hz against fixed bodies), zeta 10. All stacks use 0.1 m cubes (density 1000, friction 0.5) with sleeping off unless stated. "collapsed" means the stack toppled or exploded (speed clamp 400 m/s). "PASS" means: stands, out-of-plane drift <= 1e-4 m, out-of-plane tilt <= 0.01 deg, and in-plane rotation of every box over the last 30 s <= 0.01 deg.

Metric note: the S-1 "tilt" mixed in-plane rotation with out-of-plane tilt. With `LockedAxes` the out-of-plane drift and tilt are exactly 0 by construction, so S-1 only ever measured in-plane stack stability. The tables separate the two.

### Q1 stack, 60 s at 60 Hz, sleeping off, cube side 0.1 m unless stated

| settings | n | final top sag (m) | max x (m) | out-of-plane z drift (m) | out-of-plane tilt (deg) | in-plane rot, last 30 s (deg) | max speed last 30 s (m/s) | ms/step | verdict |
|---|---|---|---|---|---|---|---|---|---|
| 3D free cubes, defaults | 5 | -0.0059 | 1.48e-3 | 1.47e-3 | 0.2711 | 0.0000 | 3.03e-6 | 0.008 | stands, tilt over |
| 3D free cubes, defaults | 10 | -0.0255 | 7.33e-3 | 6.94e-3 | 0.5642 | 0.0000 | 1.93e-6 | 0.011 | stands, tilt over |
| 3D free cubes, defaults | 20 | -0.1063 | 1.87e-2 | 1.76e-2 | 0.6652 | 0.2373 | 5.30e-3 | 0.020 | stands, tilt over |
| 3D free cubes, defaults | 30 | -0.2423 | 2.87e-2 | 2.68e-2 | 0.8174 | 0.6106 | 7.93e-3 | 0.027 | stands, tilt over |
| 3D free cubes, defaults | 50 | -0.6801 | 4.81e-2 | 4.64e-2 | 1.1027 | 0.7390 | 7.15e-3 | 0.044 | stands, tilt over |
| LockedAxes, defaults | 5 | -0.0037 | 0.00e0 | 0.00e0 | 0.0000 | 0.0001 | 3.11e-6 | 0.008 | **PASS** |
| LockedAxes, defaults | 10 | -0.0160 | 0.00e0 | 0.00e0 | 0.0000 | 0.0001 | 8.42e-7 | 0.012 | **PASS** |
| LockedAxes, defaults | 20 | -0.0664 | 0.00e0 | 0.00e0 | 0.0000 | 0.0001 | 1.27e-6 | 0.020 | **PASS** |
| LockedAxes, defaults | 30 | -13032.6854 | 1.11e2 | 0.00e0 | 0.0000 | 180.0000 | 4.00e2 | 0.026 | collapsed |
| LockedAxes, defaults | 50 | -13545.2166 | 1.46e2 | 0.00e0 | 0.0000 | 180.0000 | 4.00e2 | 0.039 | collapsed |
| GenericJoint-to-anchor, defaults | 5 | -0.0054 | 6.06e-2 | 4.42e-8 | 0.3422 | 6.1873 | 5.76e-2 | 0.012 | collapsed |
| GenericJoint-to-anchor, defaults | 10 | -0.9001 | 1.40e0 | 6.70e-6 | 1.4041 | 180.0000 | 5.30e-3 | 0.023 | collapsed |
| GenericJoint-to-anchor, defaults | 20 | -1.7003 | 1.13e0 | 3.14e-5 | 2.6898 | 179.9360 | 8.28e-2 | 0.047 | collapsed |
| GenericJoint-to-anchor, defaults | 30 | -2.8002 | 1.79e0 | 3.03e-5 | 5.2871 | 180.0000 | 9.54e-1 | 0.068 | collapsed |
| GenericJoint-to-anchor, defaults | 50 | -4.6997 | 3.13e0 | 4.50e-4 | 12.6285 | 180.0000 | 5.02e-2 | 0.132 | collapsed |

#### n = 50: solver iterations x contact frequency x pgs (60 Hz)

| settings | n | final top sag (m) | max x (m) | out-of-plane z drift (m) | out-of-plane tilt (deg) | in-plane rot, last 30 s (deg) | max speed last 30 s (m/s) | ms/step | verdict |
|---|---|---|---|---|---|---|---|---|---|
| 3D free cubes, iters=4 pgs=1 f=30/60 default | 50 | -0.6801 | 4.81e-2 | 4.64e-2 | 1.1027 | 0.7390 | 7.15e-3 | 0.049 | stands, tilt over |
| 3D free cubes, iters=4 pgs=4 f=30/60 default | 50 | -0.6799 | 1.94e-2 | 1.72e-2 | 0.3518 | 0.2362 | 2.56e-3 | 0.057 | stands, tilt over |
| 3D free cubes, iters=4 pgs=1 f=60 | 50 | -0.1731 | 5.63e-2 | 5.62e-2 | 1.2641 | 0.8522 | 1.82e-2 | 0.046 | collapsed |
| 3D free cubes, iters=4 pgs=4 f=60 | 50 | -0.1726 | 1.49e-2 | 1.45e-2 | 0.2806 | 0.2195 | 4.04e-3 | 0.055 | stands, tilt over |
| 3D free cubes, iters=8 pgs=1 f=30/60 default | 50 | -0.6800 | 2.84e-2 | 2.42e-2 | 0.9188 | 0.3552 | 3.41e-3 | 0.070 | stands, tilt over |
| 3D free cubes, iters=8 pgs=4 f=30/60 default | 50 | -0.6799 | 1.53e-2 | 1.28e-2 | 0.2591 | 0.1962 | 1.83e-3 | 0.093 | stands, tilt over |
| 3D free cubes, iters=8 pgs=1 f=60 | 50 | -0.1726 | 1.25e-2 | 1.23e-2 | 0.2747 | 0.1654 | 2.74e-3 | 0.070 | stands, tilt over |
| 3D free cubes, iters=8 pgs=4 f=60 | 50 | -0.1726 | 5.63e-3 | 4.97e-3 | 0.1018 | 0.0682 | 1.15e-3 | 0.092 | stands, tilt over |
| 3D free cubes, iters=16 pgs=1 f=30/60 default | 50 | -0.6803 | 8.38e-2 | 7.62e-2 | 5.8210 | 1.1483 | 1.44e-2 | 0.124 | collapsed |
| 3D free cubes, iters=16 pgs=4 f=30/60 default | 50 | -0.6799 | 2.05e-2 | 1.66e-2 | 0.2643 | 0.2428 | 2.59e-3 | 0.168 | stands, tilt over |
| 3D free cubes, iters=16 pgs=1 f=60 | 50 | -0.1726 | 7.58e-3 | 6.49e-3 | 0.2373 | 0.0839 | 1.42e-3 | 0.123 | stands, tilt over |
| 3D free cubes, iters=16 pgs=4 f=60 | 50 | -0.1726 | 4.63e-3 | 3.90e-3 | 0.0804 | 0.0554 | 8.60e-4 | 0.167 | stands, tilt over |
| LockedAxes, iters=4 pgs=1 f=30/60 default | 50 | -13545.2166 | 1.46e2 | 0.00e0 | 0.0000 | 180.0000 | 4.00e2 | 0.038 | collapsed |
| LockedAxes, iters=4 pgs=4 f=30/60 default | 50 | -0.4249 | 0.00e0 | 0.00e0 | 0.0000 | 0.0003 | 2.77e-5 | 0.055 | **PASS** |
| LockedAxes, iters=4 pgs=1 f=60 | 50 | -13471.8650 | 1.89e2 | 0.00e0 | 0.0000 | 180.0000 | 4.00e2 | 0.039 | collapsed |
| LockedAxes, iters=4 pgs=4 f=60 | 50 | -0.1079 | 0.00e0 | 0.00e0 | 0.0000 | 0.0005 | 2.70e-5 | 0.054 | **PASS** |
| LockedAxes, iters=8 pgs=1 f=30/60 default | 50 | -0.4249 | 0.00e0 | 0.00e0 | 0.0000 | 0.0006 | 6.62e-5 | 0.069 | **PASS** |
| LockedAxes, iters=8 pgs=4 f=30/60 default | 50 | -0.4249 | 0.00e0 | 0.00e0 | 0.0000 | 0.0004 | 5.61e-5 | 0.092 | **PASS** |
| LockedAxes, iters=8 pgs=1 f=60 | 50 | -0.1079 | 0.00e0 | 0.00e0 | 0.0000 | 0.0004 | 1.30e-5 | 0.069 | **PASS** |
| LockedAxes, iters=8 pgs=4 f=60 | 50 | -0.1079 | 0.00e0 | 0.00e0 | 0.0000 | 0.0004 | 4.57e-5 | 0.091 | **PASS** |
| LockedAxes, iters=16 pgs=1 f=30/60 default | 50 | -0.4249 | 0.00e0 | 0.00e0 | 0.0000 | 0.0007 | 5.58e-5 | 0.122 | **PASS** |
| LockedAxes, iters=16 pgs=4 f=30/60 default | 50 | -0.4250 | 0.00e0 | 0.00e0 | 0.0000 | 0.0005 | 1.54e-4 | 0.167 | **PASS** |
| LockedAxes, iters=16 pgs=1 f=60 | 50 | -0.1079 | 0.00e0 | 0.00e0 | 0.0000 | 0.0004 | 5.62e-5 | 0.123 | **PASS** |
| LockedAxes, iters=16 pgs=4 f=60 | 50 | -0.1079 | 0.00e0 | 0.00e0 | 0.0000 | 0.0004 | 1.13e-4 | 0.167 | **PASS** |
| GenericJoint-to-anchor, iters=4 pgs=1 f=30/60 default | 50 | -4.6997 | 3.13e0 | 4.50e-4 | 12.6285 | 180.0000 | 5.02e-2 | 0.115 | collapsed |
| GenericJoint-to-anchor, iters=4 pgs=4 f=30/60 default | 50 | -4.9001 | 2.05e0 | 5.34e-5 | 6.1293 | 180.0000 | 1.13e-1 | 0.149 | collapsed |
| GenericJoint-to-anchor, iters=4 pgs=1 f=60 | 50 | -4.9001 | 2.54e0 | 1.84e-5 | 4.2712 | 180.0000 | 7.49e-1 | 0.115 | collapsed |
| GenericJoint-to-anchor, iters=4 pgs=4 f=60 | 50 | -4.9001 | 2.18e0 | 4.71e-7 | 2.6819 | 180.0000 | 3.14e0 | 0.195 | collapsed |
| GenericJoint-to-anchor, iters=8 pgs=1 f=30/60 default | 50 | -4.9001 | 2.42e0 | 3.15e-5 | 5.2761 | 180.0000 | 6.72e-1 | 0.268 | collapsed |
| GenericJoint-to-anchor, iters=8 pgs=4 f=30/60 default | 50 | -4.9001 | 2.41e0 | 1.31e-7 | 1.4255 | 180.0000 | 7.38e-3 | 0.322 | collapsed |
| GenericJoint-to-anchor, iters=8 pgs=1 f=60 | 50 | -4.9001 | 4.07e0 | 5.95e-6 | 3.9800 | 180.0000 | 4.60e-1 | 0.211 | collapsed |
| GenericJoint-to-anchor, iters=8 pgs=4 f=60 | 50 | -4.9001 | 3.36e0 | 6.55e-8 | 1.6347 | 180.0000 | 3.95e-2 | 0.266 | collapsed |
| GenericJoint-to-anchor, iters=16 pgs=1 f=30/60 default | 50 | -4.6011 | 1.81e0 | 6.18e-6 | 1.6189 | 180.0000 | 6.77e-1 | 0.367 | collapsed |
| GenericJoint-to-anchor, iters=16 pgs=4 f=30/60 default | 50 | -0.6783 | 2.02e-1 | 0.00e0 | 0.2062 | 3.9939 | 1.51e-2 | 0.388 | collapsed |
| GenericJoint-to-anchor, iters=16 pgs=1 f=60 | 50 | -4.9001 | 2.45e0 | 2.55e-7 | 1.3382 | 180.0000 | 4.74e0 | 0.335 | collapsed |
| GenericJoint-to-anchor, iters=16 pgs=4 f=60 | 50 | -4.9001 | 2.46e0 | 3.69e-9 | 0.3404 | 180.0000 | 8.79e-3 | 0.524 | collapsed |

#### n = 50: more (stab iterations, zeta, 120 Hz, sleeping)

| settings | n | final top sag (m) | max x (m) | out-of-plane z drift (m) | out-of-plane tilt (deg) | in-plane rot, last 30 s (deg) | max speed last 30 s (m/s) | ms/step | verdict |
|---|---|---|---|---|---|---|---|---|---|
| 3D free cubes, iters=8 stab=4 | 50 | -0.6808 | 1.08e-1 | 8.73e-2 | 7.2646 | 1.1870 | 1.06e-2 | 0.121 | collapsed |
| 3D free cubes, iters=8 f=120 | 50 | -0.0432 | 1.39e-2 | 1.38e-2 | 0.3016 | 0.1966 | 6.72e-3 | 0.072 | stands, tilt over |
| 3D free cubes, iters=8 zeta=1 | 50 | -0.6790 | 3.37e-1 | 1.23e-1 | 3.6318 | 5.8252 | 2.74e-2 | 0.071 | collapsed |
| 3D free cubes, iters=8 120 Hz | 50 | -0.6803 | 8.38e-2 | 7.62e-2 | 5.8222 | 1.1462 | 1.43e-2 | 0.072 | collapsed |
| 3D free cubes, iters=16 120 Hz f=60 | 50 | -0.1725 | 8.86e-3 | 7.26e-3 | 0.2156 | 0.1031 | 1.65e-3 | 0.146 | stands, tilt over |
| 3D free cubes, defaults, sleeping allowed | 50 | -0.6727 | 1.36e-2 | 1.31e-2 | 1.1027 | 0.5821 | 0.00e0 | 0.003 | stands, tilt over |
| LockedAxes, iters=8 stab=4 | 50 | -4.9000 | 1.38e2 | 0.00e0 | 0.0000 | 180.0000 | 4.00e2 | 0.066 | collapsed |
| LockedAxes, iters=8 f=120 | 50 | -13323.4217 | 1.36e2 | 0.00e0 | 0.0000 | 180.0000 | 4.00e2 | 0.053 | collapsed |
| LockedAxes, iters=8 zeta=1 | 50 | -0.4249 | 0.00e0 | 0.00e0 | 0.0000 | 0.0010 | 9.69e-5 | 0.072 | **PASS** |
| LockedAxes, iters=8 120 Hz | 50 | -0.4249 | 0.00e0 | 0.00e0 | 0.0000 | 0.0009 | 5.60e-5 | 0.070 | **PASS** |
| LockedAxes, iters=16 120 Hz f=60 | 50 | -0.1079 | 0.00e0 | 0.00e0 | 0.0000 | 0.0013 | 4.48e-4 | 0.126 | **PASS** |
| LockedAxes, defaults, sleeping allowed | 50 | -13545.2166 | 1.46e2 | 0.00e0 | 0.0000 | 180.0000 | 4.00e2 | 0.036 | collapsed |
| GenericJoint-to-anchor, iters=8 stab=4 | 50 | -4.7026 | 1.67e0 | 2.66e-5 | 3.3917 | 180.0000 | 5.28e-1 | 0.406 | collapsed |
| GenericJoint-to-anchor, iters=8 f=120 | 50 | -4.9000 | 4.56e0 | 1.17e-6 | 2.1254 | 180.0000 | 9.74e0 | 0.178 | collapsed |
| GenericJoint-to-anchor, iters=8 zeta=1 | 50 | -0.6791 | 4.92e-2 | 1.43e-6 | 0.5709 | 1.0130 | 6.73e-3 | 0.208 | stands, tilt over |
| GenericJoint-to-anchor, iters=8 120 Hz | 50 | -4.6751 | 2.48e0 | 2.40e-6 | 1.6480 | 180.0000 | 7.40e-1 | 0.276 | collapsed |
| GenericJoint-to-anchor, iters=16 120 Hz f=60 | 50 | -4.9001 | 2.63e0 | 3.83e-7 | 0.5151 | 180.0000 | 5.58e0 | 0.388 | collapsed |
| GenericJoint-to-anchor, defaults, sleeping allowed | 50 | -4.7213 | 3.13e0 | 4.50e-4 | 12.6285 | 179.9996 | 0.00e0 | 0.010 | collapsed |

#### Box size (n = 50, iters=8)

| settings | n | final top sag (m) | max x (m) | out-of-plane z drift (m) | out-of-plane tilt (deg) | in-plane rot, last 30 s (deg) | max speed last 30 s (m/s) | ms/step | verdict |
|---|---|---|---|---|---|---|---|---|---|
| 3D free cubes, s=0.1 m, length_unit=1 | 50 | -0.6800 | 2.84e-2 | 2.42e-2 | 0.9188 | 0.3552 | 3.41e-3 | 0.075 | stands, tilt over |
| 3D free cubes, s=0.1 m, length_unit=0.1 | 50 | -2251.8621 | 1.65e1 | 3.02e1 | 90.0000 | 180.0000 | 4.00e1 | 0.060 | collapsed |
| 3D free cubes, s=1 m, length_unit=1 | 50 | -0.6799 | 2.85e-2 | 2.42e-2 | 0.0919 | 0.0354 | 3.41e-3 | 0.069 | stands, tilt over |
| 3D free cubes, s=1 m, length_unit=1 | 50 | -0.6799 | 2.85e-2 | 2.42e-2 | 0.0919 | 0.0354 | 3.41e-3 | 0.069 | stands, tilt over |
| LockedAxes, s=0.1 m, length_unit=1 | 50 | -0.4249 | 0.00e0 | 0.00e0 | 0.0000 | 0.0006 | 6.62e-5 | 0.071 | **PASS** |
| LockedAxes, s=0.1 m, length_unit=0.1 | 50 | -2079.1187 | 3.32e1 | 0.00e0 | 0.0000 | 180.0000 | 4.00e1 | 0.046 | collapsed |
| LockedAxes, s=1 m, length_unit=1 | 50 | -0.4250 | 0.00e0 | 0.00e0 | 0.0000 | 0.0005 | 5.59e-4 | 0.069 | **PASS** |
| LockedAxes, s=1 m, length_unit=1 | 50 | -0.4250 | 0.00e0 | 0.00e0 | 0.0000 | 0.0005 | 5.59e-4 | 0.069 | **PASS** |
| GenericJoint-to-anchor, s=0.1 m, length_unit=1 | 50 | -4.9001 | 2.42e0 | 3.15e-5 | 5.2761 | 180.0000 | 6.72e-1 | 0.193 | collapsed |
| GenericJoint-to-anchor, s=0.1 m, length_unit=0.1 | 50 | -4.6004 | 1.39e0 | 1.47e-3 | 4.0258 | 180.0000 | 8.81e-1 | 0.184 | collapsed |
| GenericJoint-to-anchor, s=1 m, length_unit=1 | 50 | -49.0001 | 4.92e1 | 7.39e-6 | 0.5239 | 180.0000 | 3.71e1 | 0.164 | collapsed |
| GenericJoint-to-anchor, s=1 m, length_unit=1 | 50 | -49.0001 | 4.92e1 | 7.39e-6 | 0.5239 | 180.0000 | 3.71e1 | 0.163 | collapsed |

#### LockedAxes margin: iterations x stack height (60 Hz, pgs=1, default softness)

| settings | n | final top sag (m) | max x (m) | out-of-plane z drift (m) | out-of-plane tilt (deg) | in-plane rot, last 30 s (deg) | max speed last 30 s (m/s) | ms/step | verdict |
|---|---|---|---|---|---|---|---|---|---|
| LockedAxes, iters=4 | 30 | -13032.6854 | 1.11e2 | 0.00e0 | 0.0000 | 180.0000 | 4.00e2 | 0.025 | collapsed |
| LockedAxes, iters=4 | 40 | -13805.1707 | 1.41e2 | 0.00e0 | 0.0000 | 180.0000 | 4.00e2 | 0.031 | collapsed |
| LockedAxes, iters=4 | 50 | -13545.2166 | 1.46e2 | 0.00e0 | 0.0000 | 180.0000 | 4.00e2 | 0.038 | collapsed |
| LockedAxes, iters=4 | 70 | -13296.7547 | 2.02e2 | 0.00e0 | 0.0000 | 180.0000 | 4.00e2 | 0.050 | collapsed |
| LockedAxes, iters=4 | 100 | -13253.5438 | 2.15e2 | 0.00e0 | 0.0000 | 179.9984 | 4.00e2 | 0.061 | collapsed |
| LockedAxes, iters=5 | 30 | -0.1514 | 0.00e0 | 0.00e0 | 0.0000 | 0.0002 | 2.14e-5 | 0.032 | **PASS** |
| LockedAxes, iters=5 | 40 | -0.2709 | 0.00e0 | 0.00e0 | 0.0000 | 0.0002 | 2.45e-5 | 0.040 | **PASS** |
| LockedAxes, iters=5 | 50 | -8922.9607 | 2.05e2 | 0.00e0 | 0.0000 | 179.9965 | 4.00e2 | 0.043 | collapsed |
| LockedAxes, iters=5 | 70 | -13287.6756 | 1.59e2 | 0.00e0 | 0.0000 | 180.0000 | 4.00e2 | 0.055 | collapsed |
| LockedAxes, iters=5 | 100 | -13497.3270 | 2.36e2 | 0.00e0 | 0.0000 | 180.0000 | 4.00e2 | 0.073 | collapsed |
| LockedAxes, iters=6 | 30 | -0.1514 | 0.00e0 | 0.00e0 | 0.0000 | 0.0003 | 2.55e-5 | 0.035 | **PASS** |
| LockedAxes, iters=6 | 40 | -0.2709 | 0.00e0 | 0.00e0 | 0.0000 | 0.0002 | 4.20e-5 | 0.045 | **PASS** |
| LockedAxes, iters=6 | 50 | -0.4249 | 0.00e0 | 0.00e0 | 0.0000 | 0.0004 | 1.52e-5 | 0.057 | **PASS** |
| LockedAxes, iters=6 | 70 | -12767.1590 | 1.94e2 | 0.00e0 | 0.0000 | 180.0000 | 4.00e2 | 0.066 | collapsed |
| LockedAxes, iters=6 | 100 | -10470.0906 | 3.01e2 | 0.00e0 | 0.0000 | 179.9987 | 4.00e2 | 0.077 | collapsed |
| LockedAxes, iters=8 | 30 | -0.1514 | 0.00e0 | 0.00e0 | 0.0000 | 0.0004 | 3.17e-5 | 0.044 | **PASS** |
| LockedAxes, iters=8 | 40 | -0.2709 | 0.00e0 | 0.00e0 | 0.0000 | 0.0002 | 2.97e-5 | 0.055 | **PASS** |
| LockedAxes, iters=8 | 50 | -0.4249 | 0.00e0 | 0.00e0 | 0.0000 | 0.0006 | 6.62e-5 | 0.070 | **PASS** |
| LockedAxes, iters=8 | 70 | -0.8365 | 0.00e0 | 0.00e0 | 0.0000 | 0.0005 | 1.14e-4 | 0.095 | **PASS** |
| LockedAxes, iters=8 | 100 | -11813.9100 | 1.93e2 | 0.00e0 | 0.0000 | 179.9999 | 4.00e2 | 0.098 | collapsed |

### Q2 four-bar: impulse vs multibody (crank 0.1, coupler 0.35, rocker 0.3, ground 0.4; motor 1 rev/s; P = coupler point)

Deviation = |P_L - exact P(theta_L)| at the *measured* crank angle theta_L, so phase lag does not count. 5 s = 5 revolutions.

| style | gravity | Hz | iters/pgs | multibodies | max P dev (mm) | max pin gap at B (mm) | crank rate error | ms/step |
|---|---|---|---|---|---|---|---|---|
| Imp3d | false | 60 | 4/1 | 0 | 2.2739 | 0.1195 | -2.35e-2 | 0.009 |
| Imp3d | false | 60 | 8/4 | 0 | 0.2840 | 0.0074 | -4.09e-3 | 0.021 |
| Imp3d | false | 120 | 8/1 | 0 | 0.4576 | 0.0157 | -5.64e-3 | 0.015 |
| Imp3d | true | 60 | 4/1 | 0 | 3.5747 | 0.2967 | -8.16e-1 | 0.005 |
| Imp3d | true | 60 | 8/4 | 0 | 0.3804 | 0.0073 | -2.14e-2 | 0.021 |
| Imp3d | true | 120 | 8/1 | 0 | 0.4605 | 0.0175 | -3.60e-2 | 0.015 |
| Reduced | false | 60 | 4/1 | 0 | 2.2739 | 0.1195 | -2.35e-2 | 0.005 |
| Reduced | false | 60 | 8/4 | 0 | 0.2840 | 0.0074 | -4.09e-3 | 0.011 |
| Reduced | false | 120 | 8/1 | 0 | 0.4576 | 0.0157 | -5.64e-3 | 0.009 |
| Reduced | true | 60 | 4/1 | 0 | 3.5747 | 0.2967 | -8.16e-1 | 0.003 |
| Reduced | true | 60 | 8/4 | 0 | 0.3804 | 0.0073 | -2.14e-2 | 0.011 |
| Reduced | true | 120 | 8/1 | 0 | 0.4605 | 0.0175 | -3.60e-2 | 0.009 |
| Multibody | false | 60 | 4/1 | 1 | 0.0720 | 0.0001 | -5.13e-5 | 0.012 |
| Multibody | false | 60 | 8/4 | 1 | 0.0110 | 0.0001 | -5.61e-5 | 0.024 |
| Multibody | false | 120 | 8/1 | 1 | 0.0050 | 0.0001 | -5.55e-5 | 0.021 |
| Multibody | true | 60 | 4/1 | 1 | 0.1278 | 0.0001 | +1.07e-5 | 0.012 |
| Multibody | true | 60 | 8/4 | 1 | 0.0106 | 0.0001 | +9.91e-6 | 0.024 |
| Multibody | true | 120 | 8/1 | 1 | 0.0086 | 0.0001 | +7.24e-6 | 0.022 |

#### Multibody merge test: N two-link pendulums

| scheme | N | multibodies | links in largest | ms/step (120 steps avg after 60 warm) |
|---|---|---|---|---|
| impulse | 5 | 0 | 0 | 0.019 |
| mb, one shared fixed anchor | 5 | 1 | 11 | 0.011 |
| mb, one fixed anchor per chain | 5 | 5 | 3 | 0.006 |
| impulse | 50 | 0 | 0 | 0.177 |
| mb, one shared fixed anchor | 50 | 1 | 101 | 3.583 |
| mb, one fixed anchor per chain | 50 | 50 | 3 | 0.048 |
| impulse | 200 | 0 | 0 | 0.391 |
| mb, one shared fixed anchor | 200 | 1 | 401 | 197.047 |
| mb, one fixed anchor per chain | 200 | 200 | 3 | 0.190 |

### Q3 passive energy and period (frictionless, 10 s, amplitude 60 deg, L = 1 m, bob r = 1 cm)

Energy change is relative to (E0 - E_lowest). Period = mean of descending zero-crossings; exact = physical-pendulum large-amplitude period via AGM. The double pendulum (2 x 0.5 m links, 90 deg start) has no closed-form period (n/a). `MB_DAMP=1` env keeps rapier's default multibody damping (0.1 per angular dof).

| system | style | Hz | iters/pgs | max energy rise | max energy drop | period (s) | exact (s) | period error | ms/step |
|---|---|---|---|---|---|---|---|---|---|
| single | Rev3d | 60 | 4/1 | +0.000e0 | -1.302e-1 | 2.14185 | 2.15292 | -5.142e-3 | 0.0044 |
| single | Rev3d | 60 | 8/4 | +0.000e0 | -6.940e-2 | 2.14711 | 2.15292 | -2.698e-3 | 0.0158 |
| single | Rev3d | 120 | 8/1 | +0.000e0 | -3.588e-2 | 2.14994 | 2.15292 | -1.383e-3 | 0.0063 |
| single | Rev3d | 240 | 8/1 | +0.000e0 | -1.825e-2 | 2.15140 | 2.15292 | -7.030e-4 | 0.0069 |
| single | Reduced | 60 | 4/1 | +0.000e0 | -1.302e-1 | 2.14185 | 2.15292 | -5.142e-3 | 0.0023 |
| single | Reduced | 60 | 8/4 | +0.000e0 | -6.941e-2 | 2.14711 | 2.15292 | -2.698e-3 | 0.0042 |
| single | Reduced | 120 | 8/1 | +0.000e0 | -3.589e-2 | 2.14994 | 2.15292 | -1.385e-3 | 0.0034 |
| single | Reduced | 240 | 8/1 | +0.000e0 | -1.824e-2 | 2.15140 | 2.15292 | -7.041e-4 | 0.0033 |
| single | Multibody | 60 | 4/1 | +1.839e-2 | -1.832e-2 | 2.15291 | 2.15292 | -3.602e-6 | 0.0040 |
| single | Multibody | 60 | 8/4 | +9.186e-3 | -9.172e-3 | 2.15292 | 2.15292 | -1.165e-6 | 0.0073 |
| single | Multibody | 120 | 8/1 | +4.592e-3 | -4.591e-3 | 2.15292 | 2.15292 | -5.079e-7 | 0.0070 |
| single | Multibody | 240 | 8/1 | +2.303e-3 | -2.295e-3 | 2.15292 | 2.15292 | -4.125e-8 | 0.0061 |
| double (2x0.5 m, 90 deg) | Rev3d | 60 | 4/1 | +0.000e0 | -3.336e-1 | n/a | 1.67445 | n/a | 0.0053 |
| double (2x0.5 m, 90 deg) | Rev3d | 60 | 8/4 | +0.000e0 | -2.111e-1 | n/a | 1.67445 | n/a | 0.0147 |
| double (2x0.5 m, 90 deg) | Rev3d | 120 | 8/1 | +0.000e0 | -1.205e-1 | n/a | 1.67445 | n/a | 0.0100 |
| double (2x0.5 m, 90 deg) | Rev3d | 240 | 8/1 | +0.000e0 | -7.564e-2 | n/a | 1.67445 | n/a | 0.0099 |
| double (2x0.5 m, 90 deg) | Reduced | 60 | 4/1 | +0.000e0 | -3.336e-1 | n/a | 1.67445 | n/a | 0.0032 |
| double (2x0.5 m, 90 deg) | Reduced | 60 | 8/4 | +0.000e0 | -2.111e-1 | n/a | 1.67445 | n/a | 0.0066 |
| double (2x0.5 m, 90 deg) | Reduced | 120 | 8/1 | +0.000e0 | -1.205e-1 | n/a | 1.67445 | n/a | 0.0052 |
| double (2x0.5 m, 90 deg) | Reduced | 240 | 8/1 | +0.000e0 | -7.561e-2 | n/a | 1.67445 | n/a | 0.0053 |
| double (2x0.5 m, 90 deg) | Multibody | 60 | 4/1 | +6.549e-3 | -1.423e-1 | n/a | 1.67445 | n/a | 0.0063 |
| double (2x0.5 m, 90 deg) | Multibody | 60 | 8/4 | +8.285e-2 | -6.999e-2 | n/a | 1.67445 | n/a | 0.0114 |
| double (2x0.5 m, 90 deg) | Multibody | 120 | 8/1 | +4.552e-2 | -3.646e-2 | n/a | 1.67445 | n/a | 0.0110 |
| double (2x0.5 m, 90 deg) | Multibody | 240 | 8/1 | +1.678e-3 | -1.837e-2 | n/a | 1.67445 | n/a | 0.0110 |

### Q4 size sweep (cube/pendulum of size s; density 1000, g 9.81, 60 Hz, iters 4/pgs 1 defaults)

Box: resting cube on a floor, 5 s. jitter = max |v| after the first second; sink = penetration / s (positive = sunk into floor). Pendulum: length s, bob r = s/100, amplitude 60 deg, 10 s (or the stated Hz).

| s | length_unit | box jitter (m/s) | box jitter (s per s) | box sink / s | pendulum Hz | steps per period | pendulum period error | pendulum energy rise |
|---|---|---|---|---|---|---|---|---|
| 0.001 | 1 | 1.19e-9 | 1.19e-6 | 6.90e-2 | 60 | 4.1 | +7.942e-1 | +5.04e1 |
| 0.001 | 1 | 1.19e-9 | 1.19e-6 | 6.90e-2 | 1469 | 100.0 | -1.389e-2 | +0.00e0 |
| 0.001 | 0.001 | 2.21e-9 | 2.21e-6 | 6.90e-2 | 60 | 4.1 | +1.203e0 | +1.51e1 |
| 0.001 | 0.001 | 2.21e-9 | 2.21e-6 | 6.90e-2 | 1469 | 100.0 | -1.389e-2 | +0.00e0 |
| 0.01 | 1 | 1.08e-8 | 1.08e-6 | 6.90e-3 | 60 | 12.9 | -4.368e-2 | +0.00e0 |
| 0.01 | 1 | 1.08e-8 | 1.08e-6 | 6.90e-3 | 464 | 100.0 | -1.389e-2 | +0.00e0 |
| 0.01 | 0.01 | 1.11e-8 | 1.11e-6 | 6.90e-3 | 60 | 12.9 | -4.368e-2 | +0.00e0 |
| 0.01 | 0.01 | 1.11e-8 | 1.11e-6 | 6.90e-3 | 464 | 100.0 | -1.389e-2 | +0.00e0 |
| 0.1 | 1 | 8.76e-8 | 8.76e-7 | 6.90e-4 | 60 | 40.8 | -2.634e-2 | +0.00e0 |
| 0.1 | 1 | 8.76e-8 | 8.76e-7 | 6.90e-4 | 147 | 100.0 | -1.389e-2 | +0.00e0 |
| 0.1 | 0.1 | 8.76e-8 | 8.76e-7 | 6.90e-4 | 60 | 40.8 | -2.634e-2 | +0.00e0 |
| 0.1 | 0.1 | 8.76e-8 | 8.76e-7 | 6.90e-4 | 147 | 100.0 | -1.389e-2 | +0.00e0 |
| 1 | 1 | 6.54e-7 | 6.54e-7 | 6.88e-5 | 60 | 129.2 | -5.142e-3 | +0.00e0 |
| 1 | 1 | 6.54e-7 | 6.54e-7 | 6.88e-5 | 60 | 129.2 | -5.142e-3 | +0.00e0 |
| 1 | 1 | 6.54e-7 | 6.54e-7 | 6.88e-5 | 60 | 129.2 | -5.142e-3 | +0.00e0 |
| 1 | 1 | 6.54e-7 | 6.54e-7 | 6.88e-5 | 60 | 129.2 | -5.142e-3 | +0.00e0 |
| 10 | 1 | 1.11e-5 | 1.11e-6 | 6.58e-6 | 60 | 408.5 | -5.933e-4 | +0.00e0 |
| 10 | 1 | 1.11e-5 | 1.11e-6 | 6.58e-6 | 60 | 408.5 | -5.933e-4 | +0.00e0 |
| 10 | 10 | 1.11e-5 | 1.11e-6 | 6.58e-6 | 60 | 408.5 | -5.933e-4 | +0.00e0 |
| 10 | 10 | 1.11e-5 | 1.11e-6 | 6.58e-6 | 60 | 408.5 | -5.933e-4 | +0.00e0 |

### Q5 R oracle (reference integrator: maximal coords, Lagrange multipliers, RK4 + position/velocity projection)

#### Pendulum period (amplitude 60 deg, L = 1 m, bob r = 1 cm, 12 s)

| dt | R period (s) | exact (s) | error |
|---|---|---|---|
| 0.01667 | 2.152918 | 2.152918 | +4.39e-8 |
| 0.00417 | 2.152918 | 2.152918 | -1.71e-9 |
| 0.00100 | 2.152918 | 2.152918 | -2.84e-11 |

#### Four-bar: coupler point P vs exact closed form P(theta), same crank angle

K trace (gradiance-kinematics, 720 samples, linear interpolation in theta): max dev **0.0014 mm** (first K theta sample 0.00873, n = 720)

| tracer | gravity | Hz / dt | max P deviation from exact (mm) | extra |
|---|---|---|---|---|
| R (prescribed crank angle) | false | 60 Hz | 0.0000 | |
| R (prescribed crank angle) | false | 240 Hz | 0.0000 | |
| R (prescribed crank angle) | true | 60 Hz | 0.0000 | |
| R (prescribed crank angle) | true | 240 Hz | 0.0000 | |
| L Imp3d | false | 60 Hz iters 4/1 | 2.2739 | closure 0.1176 mm |
| L Imp3d | false | 60 Hz iters 8/4 | 0.2840 | closure 0.0074 mm |
| L Imp3d | false | 120 Hz iters 8/1 | 0.4576 | closure 0.0157 mm |
| L Imp3d | true | 60 Hz iters 4/1 | 3.5747 | closure 0.2967 mm |
| L Imp3d | true | 60 Hz iters 8/4 | 0.3804 | closure 0.0073 mm |
| L Imp3d | true | 120 Hz iters 8/1 | 0.4605 | closure 0.0175 mm |
| L Reduced | false | 60 Hz iters 4/1 | 2.2739 | closure 0.1177 mm |
| L Reduced | false | 60 Hz iters 8/4 | 0.2840 | closure 0.0074 mm |
| L Reduced | false | 120 Hz iters 8/1 | 0.4576 | closure 0.0157 mm |
| L Reduced | true | 60 Hz iters 4/1 | 3.5747 | closure 0.2967 mm |
| L Reduced | true | 60 Hz iters 8/4 | 0.3804 | closure 0.0073 mm |
| L Reduced | true | 120 Hz iters 8/1 | 0.4605 | closure 0.0175 mm |
| L Multibody | false | 60 Hz iters 4/1 | 0.0719 | closure 0.0001 mm |
| L Multibody | false | 60 Hz iters 8/4 | 0.0110 | closure 0.0001 mm |
| L Multibody | false | 120 Hz iters 8/1 | 0.0046 | closure 0.0001 mm |
| L Multibody | true | 60 Hz iters 4/1 | 0.1278 | closure 0.0001 mm |
| L Multibody | true | 60 Hz iters 8/4 | 0.0105 | closure 0.0001 mm |
| L Multibody | true | 120 Hz iters 8/1 | 0.0085 | closure 0.0001 mm |

## Findings that change the plan

1. **The stack collapse was solver setup, not the scene and not planarity.** `LockedAxes` stands 50 boxes for 60 s with out-of-plane drift and tilt exactly 0, in-plane rotation <= 0.001 deg and speed <= 1e-4 m/s at `num_solver_iterations = 8` (0.07 ms/step for 50 bodies), or at 4 iterations with `num_internal_pgs_iterations = 4`. Default 4 iterations explodes at n >= 30. Stable height scales with iterations at 60 Hz: 5 -> 40, 6 -> 50, 8 -> 70, and 8 fails at 100. Budget about 6 boxes per iteration, or raise `iters` with the tallest stack.
2. **Plain 3D cubes with no planar constraint never meet the 0.01 deg bar** (0.08-1.1 deg tilt, 5-50 cm lateral drift at 50 high, best 0.08 deg with iters 16, pgs 4, 60 Hz contacts). So the tilt threshold is reachable only with `LockedAxes`, where it is zero by construction. The `GenericJoint`-to-anchor plane fails for contact-heavy scenes at every setting tried, even at n = 5 with defaults. It is out for stacks.
3. **Tilted planes: rebase, do not constrain.** Rotate each plane family into its own axis-aligned sim frame (rotate gravity and poses) and use `LockedAxes` there. The anchor-joint approach is a dead end.
4. **Multibody is far more accurate but has three traps.** Rapier merges every child of one anchor body into a single multibody (confirmed: 200 two-link chains on one anchor -> 1 multibody of 401 links, 197 ms/step vs 0.19 ms with one fixed anchor per chain and 0.38 ms all-impulse), so create one anchor per chain. It also adds default viscous damping 0.1 on every free angular dof (kills a pendulum in seconds; zero it through `damping_mut`), and the zero-angle reference is the joint frames, so frames must be world-aligned at the authored pose or bodies snap (234-515 mm error on the four-bar before the fix). Fixed: single pendulum period error <= 4e-6, four-bar P deviation 0.07 mm (60 Hz, 4/1) to 0.005 mm (120 Hz, 8/1), against 2.3 mm and 0.28-0.46 mm for impulse joints. Cost is equal at this size (0.012 vs 0.009 ms/step).
5. **Passive energy.** Impulse joints only lose energy (pendulum -13 % in 10 s at 60 Hz 4/1, -3.6 % at 120 Hz 8/1; never a rise), so the 1 % bound is met only by multibody, which oscillates without drift, +-1.8 / 0.9 / 0.46 / 0.23 % at 60 (4/1), 60 (8/4), 120, 240 Hz. Pass needs 60 Hz with 8/4, or 120 Hz or more. The multibody double pendulum is noisier: +8 % rise at 60 Hz 8/4 over 10 s, +1.7 % at 240 Hz. Impulse pendulum period error is -0.51 % at 60 Hz 4/1, -0.14 % at 120 Hz 8/1; period error is set by steps per period (4 steps: +79 % and diverging; 13: -4.4 %; 41: -2.6 %; 100: -1.4 %; 129: -0.5 %), not by size.
6. **The 1.97 mm K-L gap is Rapier's, not the comparison's.** Against the exact closed-form coupler point: K 0.0014 mm (interpolation-limited), R exact for the 1-DOF four-bar (the path P(theta) is kinematic, so gravity cannot change it; R's pendulum period error is 4e-8, 4 orders inside 0.1 %), L impulse 2.3 mm (no gravity) and 3.6 mm (gravity) at 4/1, with a 0.12-0.30 mm pin gap at B. Meeting the 0.5 mm band needs 8 iters + pgs 4 or 120 Hz 8/1 (0.28-0.46 mm) or multibody. Compare K and L at equal crank angle, never equal time (motor lag shows as a -1 to -80 % rate error).
7. **Scale.** Resting jitter is <= 1e-5 m/s at all sizes 1 mm-10 m. Soft contact sinks every box by a size-independent 69 um at defaults (7 % of a 1 mm body, 7e-5 of a 1 m body), and `length_unit` does not change that; setting `length_unit` to the body size made the 50-stack explode, so leave it at 1 and keep the sim in SI metres. Contact natural frequency 60 Hz cuts 50-stack sag 4x (0.42 -> 0.11 m) and is stable at dt = 1/60; 120 Hz explodes at 60 Hz stepping. Bodies below about 1 cm need substepping (>= 100 steps per period) to be dynamically meaningful.
8. **Recommendation.** Planar mode: `LockedAxes` (translate Z, rotate X and Y) in an axis-aligned sim frame; hinges as the reduced `GenericJoint` (LIN_X|LIN_Y) on locked bodies. A plain 3D revolute on *unlocked* bodies gave numerically identical four-bar results (the Z axis keeps it planar by symmetry); `LockedAxes` plus a 3D revolute, the S-1 explosion case, was not re-tested. Solver: 60 Hz, `num_solver_iterations = 8`, pgs 1 (pgs 4 where stacks are tall or the four-bar must stay within 0.3 mm), default contact softness (60 Hz contacts if sag matters), `length_unit = 1`. Kinematic chains (linkages, pendulums) as multibody trees with one fixed anchor per chain, zeroed damping and world-aligned frames, closing loops with a single impulse joint. Sleeping off for drift tests.

Limits of this spike: f32 only, single deterministic runs (no perturbed stacks), `LockedAxes` plus multibody not tested, the R servo-driven variant was dropped (kd = 1e4 is unintegrable with RK4), and the Rev3d-vs-Reduced four-bar equality was not investigated further.
