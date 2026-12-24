struct Birth { id: u32, time: f32, life: f32 }

fn birth_at(slot: u32) -> Birth {
    var span = frame.first_interval;
    if frame.interval_count > 1u {
        var lo = 0u;
        var hi = frame.interval_count;
        while lo + 1u < hi {
            let mid = (lo + hi) / 2u;
            if intervals[mid].slot <= slot { lo = mid; } else { hi = mid; }
        }
        span = intervals[lo];
    }
    let i = slot - span.slot;
    // Invert the integral of r(t) = rate + slope*t within this interval.
    let n = span.ordinal + f32(i);
    let dt = 2.*n / max(1e-12, span.rate + sqrt(max(0., span.rate*span.rate + 2.*span.slope*n)));
    return Birth(span.first_id+i, span.start+dt, span.life+dt*span.life_slope);
}
