// NodeFlight - platform for embedded control systems
// Copyright (C) Max Sikström
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <https://www.gnu.org/licenses/>.

//! Rate of the samples of a live plot.

use std::num::NonZeroU16;
use std::time::Duration;

/// Largest rate of a live plot without a choice of the user, in samples per
/// second.
///
/// Every sample takes time of the processor of the device. At this rate, a
/// stream takes about 1 to 6 percentage points for 1 to 16 values. The numbers
/// are not measured at this rate: they are calculated in proportion from the
/// measurement at 8000 samples per second in `docs/nfdevice.md`, and the one for
/// 16 values is extrapolated from up to 8 sources.
pub const DEFAULT_RATE: u32 = 500;

/// Returns the smallest decimation that gives at most [`DEFAULT_RATE`] samples
/// per second for the period of a schedule, or `u16::MAX` if none does.
///
/// The device takes every n-th sample without a filter. A vibration above half
/// of the rate of the samples appears as a slower one.
///
/// The period counts as rounded to nanoseconds: 1/3000 s is 333333 ns and gives
/// 6, though 6 of these periods are 2 ns shorter than 1/500 s.
pub fn default_decimation(period: Duration) -> NonZeroU16 {
    let interval = Duration::from_secs(1).as_nanos() / u128::from(DEFAULT_RATE);
    let period = period.as_nanos();
    // `None` for a period of 0.
    let nearest = (interval + period / 2).checked_div(period);
    let decimation = nearest.map(|nearest| {
        let is_exact = interval.abs_diff(nearest * period) <= nearest;
        if is_exact {
            nearest
        } else {
            interval.div_ceil(period)
        }
    });
    let decimation = decimation.and_then(|count| u16::try_from(count.max(1)).ok());
    decimation
        .and_then(NonZeroU16::new)
        .unwrap_or(NonZeroU16::MAX)
}
