use simulation::HullParameters;

/// The impulse of a blow that harms no hull.
pub const SAFE_COLLISION_IMPULSE_N_S: f64 = 100.0;
const COLLISION_IMPULSE_PER_DAMAGE_N_S: f64 = 8.0;
const BOW_STRENGTH_MULTIPLIER: f64 = 2.0;
const SIDE_STRENGTH_MULTIPLIER: f64 = 1.0;
const STERN_STRENGTH_MULTIPLIER: f64 = 0.6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HullPart {
    Bow,
    Side,
    Stern,
}

impl HullPart {
    /// What a blow `contact_x_m` ahead of the hull's middle hits.
    pub fn hit(hull: HullParameters, contact_x_m: f64) -> Self {
        if contact_x_m >= hull.length_m / 2.0 - hull.bow_length_m {
            Self::Bow
        } else if contact_x_m <= -hull.length_m / 4.0 {
            Self::Stern
        } else {
            Self::Side
        }
    }
}

/// How many hundredths of a hull a blow destroys, `contact_x_m` ahead of its
/// middle.
pub fn hull_damage(hull: HullParameters, impulse_n_s: f64, contact_x_m: f64) -> f64 {
    let strength = match HullPart::hit(hull, contact_x_m) {
        HullPart::Bow => BOW_STRENGTH_MULTIPLIER,
        HullPart::Side => SIDE_STRENGTH_MULTIPLIER,
        HullPart::Stern => STERN_STRENGTH_MULTIPLIER,
    };
    (impulse_n_s - SAFE_COLLISION_IMPULSE_N_S).max(0.0)
        / (COLLISION_IMPULSE_PER_DAMAGE_N_S * strength)
}
