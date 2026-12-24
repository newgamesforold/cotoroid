// SPDX-License-Identifier: GPL-3.0-or-later

//! The vector routines: `Vector`, `VectorMagnitude`, `VectorNormalize`,
//! `AngleToVector` and `VectorToAngle`.
//!
//! # Conventions (decisions, with their evidence)
//!
//! * **Angles are degrees**, as everywhere else a script sees an
//!   orientation (`GetFacing`, `SetFacing`, the `fOrientation` of
//!   `Location`). KotOR.js converts with `degrees * pi / 180`. (reone passes
//!   the argument straight to `cos`/`sin`, i.e. as radians; that is an
//!   unfinished port, since every other orientation routine in reone
//!   converts with `glm::degrees`.)
//! * **Angle 0 is the +x axis ("east") and angles grow counter-clockwise**
//!   in the x-y plane: `AngleToVector(a) = (cos a, sin a, 0)` and
//!   `VectorToAngle(v) = atan2(v.y, v.x)` (KotOR.js, which is the only
//!   reference engine that implements both directions).
//! * **`VectorToAngle` returns `[0, 360)`.** KotOR.js adds 360 to a negative
//!   result. A negative result that rounds to exactly `360.0` is returned as
//!   `0.0` so the range really is half-open.
//! * **`AngleToVector` reduces its argument modulo 360 first** (KotOR.js does
//!   the same), which keeps large angles accurate. `%` on floats is `fmod`,
//!   which is exact (no rounding), so it is deterministic everywhere. The
//!   result is then converted to radians by one multiplication and handed to
//!   [`math::cos`] / [`math::sin`] (ADR-0006: no libm trigonometry).
//! * **Degenerate inputs are defined, never NaN, never an abort**
//!   (xoreos computes `0/0` for the zero vector, reone calls
//!   `glm::normalize`, which is NaN as well; KotOR.js's `THREE.normalize`
//!   leaves the zero vector unchanged. A NaN would poison script state, so
//!   Cotoroid follows KotOR.js):
//!   * `VectorNormalize` of the zero vector, or of a vector with a NaN or
//!     infinite component, is the zero vector. A vector whose squared length
//!     under- or overflows `f32`, or falls in the subnormal range where
//!     precision is lost (components below about `1e-19` or above `1e19`), is
//!     normalised after scaling by its largest component, so its direction
//!     is still right.
//!   * `VectorToAngle` of the zero vector, or of a vector with a NaN
//!     component, is `0.0`.
//!   * `AngleToVector` of a NaN or infinite angle is `(1, 0, 0)` (angle 0).
//! * `VectorMagnitude` is IEEE `sqrt(x*x + y*y + z*z)` with no special
//!   cases: it is `0.0` for the zero vector, and NaN or infinity propagate
//!   (a component of 1e30 overflows the sum of squares to infinity, as it
//!   does in single precision in the original). The prototype comment says
//!   "Return value on error: 0.0f"; the routine has no error condition.

use crate::binding::BindError;
use crate::nss::NssType;
use crate::vm::{ActionCall, HostError, HostValue, Vector};

use super::{ActionBinder, ActionEnv, add, float_arg, math, vector_arg};

/// `180 / pi`, rounded to `f32`.
pub const RADIANS_TO_DEGREES: f32 = 57.295_78;
/// `pi / 180`, rounded to `f32`.
pub const DEGREES_TO_RADIANS: f32 = 0.017_453_292;

fn is_finite_vector(v: Vector) -> bool {
    v.x.is_finite() && v.y.is_finite() && v.z.is_finite()
}

/// The length of `v`: `sqrt(x*x + y*y + z*z)` in single precision.
#[must_use]
pub fn magnitude(v: Vector) -> f32 {
    math::sqrt(v.x * v.x + v.y * v.y + v.z * v.z)
}

/// `v` scaled to length one; the zero vector (and any vector with a
/// non-finite component) gives the zero vector. See the module
/// documentation.
#[must_use]
pub fn normalize(v: Vector) -> Vector {
    if !is_finite_vector(v) {
        return Vector::default();
    }
    let squares = v.x * v.x + v.y * v.y + v.z * v.z;
    if squares.is_finite() && squares >= f32::MIN_POSITIVE {
        let len = math::sqrt(squares);
        return Vector::new(v.x / len, v.y / len, v.z / len);
    }
    // The squares underflowed (to zero or to a subnormal, which has lost
    // precision) or overflowed to infinity. Scale by the largest component
    // (all finite here) and normalise that.
    let m = v.x.abs().max(v.y.abs()).max(v.z.abs());
    if m == 0.0 {
        return Vector::default();
    }
    let s = Vector::new(v.x / m, v.y / m, v.z / m);
    let l = magnitude(s);
    Vector::new(s.x / l, s.y / l, s.z / l)
}

/// The unit vector `(cos a, sin a, 0)` for an angle `a` in degrees, 0 along
/// +x, counter-clockwise.
#[must_use]
pub fn angle_to_vector(degrees: f32) -> Vector {
    let a = if degrees.is_finite() {
        degrees % 360.0
    } else {
        0.0
    };
    let radians = a * DEGREES_TO_RADIANS;
    Vector::new(math::cos(radians), math::sin(radians), 0.0)
}

/// The angle of `v` in the x-y plane, in degrees in `[0, 360)`, 0 along +x,
/// counter-clockwise; `0.0` for a vector with no horizontal extent.
#[must_use]
pub fn vector_to_angle(v: Vector) -> f32 {
    if v.x.is_nan() || v.y.is_nan() || (v.x == 0.0 && v.y == 0.0) {
        return 0.0;
    }
    let degrees = math::atan2(v.y, v.x) * RADIANS_TO_DEGREES;
    if degrees.is_nan() {
        return 0.0;
    }
    if degrees < 0.0 {
        let wrapped = degrees + 360.0;
        // -1e-9 + 360.0 rounds to 360.0 in single precision.
        if wrapped >= 360.0 { 0.0 } else { wrapped }
    } else if degrees >= 360.0 {
        0.0
    } else {
        degrees
    }
}

fn vector_h<S: ActionEnv>(_env: &mut S, call: ActionCall<'_>) -> Result<HostValue, HostError> {
    Ok(HostValue::Vector(Vector::new(
        float_arg(&call, 0)?,
        float_arg(&call, 1)?,
        float_arg(&call, 2)?,
    )))
}

fn vector_magnitude_h<S: ActionEnv>(
    _env: &mut S,
    call: ActionCall<'_>,
) -> Result<HostValue, HostError> {
    Ok(HostValue::Float(magnitude(vector_arg(&call, 0)?)))
}

fn vector_normalize_h<S: ActionEnv>(
    _env: &mut S,
    call: ActionCall<'_>,
) -> Result<HostValue, HostError> {
    Ok(HostValue::Vector(normalize(vector_arg(&call, 0)?)))
}

fn angle_to_vector_h<S: ActionEnv>(
    _env: &mut S,
    call: ActionCall<'_>,
) -> Result<HostValue, HostError> {
    Ok(HostValue::Vector(angle_to_vector(float_arg(&call, 0)?)))
}

fn vector_to_angle_h<S: ActionEnv>(
    _env: &mut S,
    call: ActionCall<'_>,
) -> Result<HostValue, HostError> {
    Ok(HostValue::Float(vector_to_angle(vector_arg(&call, 0)?)))
}

pub(super) fn register<S: ActionEnv>(binder: &mut ActionBinder<S>) -> Result<(), BindError> {
    use NssType::{Float, Vector as Vec3};
    add(
        binder,
        "Vector",
        Vec3,
        &[Float, Float, Float],
        vector_h::<S>,
    )?;
    add(
        binder,
        "VectorMagnitude",
        Float,
        &[Vec3],
        vector_magnitude_h::<S>,
    )?;
    add(
        binder,
        "VectorNormalize",
        Vec3,
        &[Vec3],
        vector_normalize_h::<S>,
    )?;
    add(
        binder,
        "AngleToVector",
        Vec3,
        &[Float],
        angle_to_vector_h::<S>,
    )?;
    add(
        binder,
        "VectorToAngle",
        Float,
        &[Vec3],
        vector_to_angle_h::<S>,
    )?;
    Ok(())
}
