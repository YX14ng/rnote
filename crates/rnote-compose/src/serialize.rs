// TODO: a macro would be perfect here to reduce code repetition

/// (De)Serialize a [f64] rounded to 3 decimal places
pub mod f64_dp3 {
    use serde::{Deserialize, Serialize};
    use serde::{Deserializer, Serializer};

    /// Serialize a [f64] rounded to 3 decimal places
    pub fn serialize<S: Serializer>(v: &f64, s: S) -> Result<S::Ok, S::Error> {
        const D: f64 = (10_u32.pow(3)) as f64;
        ((v * D).round() / D).serialize(s)
    }

    /// Deserialize a [f64]
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<f64, D::Error> {
        f64::deserialize(d)
    }
}

/// (De)Serialize a [`Vector2`] rounded to 3 decimal places
pub mod glam_vector2_dp3 {
    use p2d::math::Vector2;
    use serde::{Deserialize, Serialize};
    use serde::{Deserializer, Serializer};

    /// Serialize a [`Vector2`] rounded to 3 decimal places
    pub fn serialize<S: Serializer>(v: &Vector2, s: S) -> Result<S::Ok, S::Error> {
        const SCALE: f64 = (10_u32.pow(3)) as f64;
        let r: p2d::math::Vec2 = (v * SCALE).round() / SCALE;
        r.serialize(s)
    }

    /// Deserialize a [`Vector2`]
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vector2, D::Error> {
        Vector2::deserialize(d)
    }
}

/// (De)Serialize a [`p2d::glamx::DAffine2`] rounded to 3 decimal places
pub mod glam_daffine2_f64_dp3 {
    use p2d::glamx::DAffine2;
    use p2d::math::Vector2;
    use serde::{Deserialize, Serialize};
    use serde::{Deserializer, Serializer};

    /// Serialize a [`DAffine2`] with its translation rounded to 3 decimal places.
    ///
    /// The scale and rotation keep 6 significant digits instead: rounded to decimals, a
    /// shape or image shrunk far enough was saved with a zero scale and could not be drawn
    /// or exported anymore.
    pub fn serialize<S: Serializer>(v: &DAffine2, serializer: S) -> Result<S::Ok, S::Error> {
        const SCALE: Vector2 = Vector2::splat(10_u32.pow(3) as f64);
        let x_axis = v.x_axis.map(round_significant);
        let y_axis = v.y_axis.map(round_significant);
        let z_axis = (v.z_axis * SCALE).round() / SCALE;
        DAffine2::from_cols(x_axis, y_axis, z_axis).serialize(serializer)
    }

    /// Rounds `value` to 6 significant digits.
    fn round_significant(value: f64) -> f64 {
        const DIGITS: i32 = 6;
        if value == 0.0 || !value.is_finite() {
            return value;
        }
        let factor = 10_f64.powi(DIGITS - 1 - value.abs().log10().floor() as i32);
        if !factor.is_finite() {
            return value;
        }
        (value * factor).round() / factor
    }

    /// Deserialize a [`DAffine2`]
    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<DAffine2, D::Error> {
        DAffine2::deserialize(deserializer)
    }
}

/// (De)Serialize a [Cuboid] rounded to 3 decimal places
pub mod p2d_cuboid_dp3 {
    use p2d::shape::Cuboid;
    use serde::{Deserialize, Serialize};
    use serde::{Deserializer, Serializer};

    /// Serialize a [Cuboid] rounded to 3 decimal places
    pub fn serialize<S: Serializer>(v: &Cuboid, s: S) -> Result<S::Ok, S::Error> {
        const D: f64 = (10_u32.pow(3)) as f64;
        let a = (v.half_extents * D).round();
        Cuboid::new(a / D).serialize(s)
    }

    /// Deserialize a [Cuboid]
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Cuboid, D::Error> {
        Cuboid::deserialize(d)
    }
}

/// (De)Serialize bytes with base64 encoding
pub mod sliceu8_base64 {
    use base64::Engine;
    use serde::{Deserialize, Serialize};
    use serde::{Deserializer, Serializer};

    /// Serialize bytes as base64 encoded
    pub fn serialize<S: Serializer>(v: impl AsRef<[u8]>, s: S) -> Result<S::Ok, S::Error> {
        String::serialize(&base64::engine::general_purpose::STANDARD.encode(v), s)
    }

    /// Deserialize base64 encoded bytes
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        base64::engine::general_purpose::STANDARD
            .decode(String::deserialize(d)?.as_bytes())
            .map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use crate::Transformable;
    use crate::shapes::Rectangle;
    use p2d::math::Vector2;

    fn saved_and_loaded(rectangle: &Rectangle) -> Rectangle {
        serde_json::from_str(&serde_json::to_string(rectangle).unwrap()).unwrap()
    }

    #[test]
    fn a_tiny_scale_survives_saving() {
        let mut image = Rectangle::from_half_extents(Vector2::ZERO, Vector2::new(1000.0, 800.0));
        image.scale(Vector2::splat(0.0004));

        let loaded = saved_and_loaded(&image);

        let scale = loaded.affine.x_axis[0];
        assert!((scale - 0.0004).abs() < 0.0004 * 0.01, "scale {scale}");
        assert!(loaded.affine.matrix2.determinant() != 0.0);
    }

    #[test]
    fn positions_keep_three_decimals() {
        let rectangle = Rectangle::from_half_extents(Vector2::new(10.123456, 5.5), Vector2::ONE);

        let loaded = saved_and_loaded(&rectangle);

        assert_eq!(loaded.affine.translation, Vector2::new(10.123, 5.5));
    }
}
