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

//! Example packets E1 to E48 and E56 to E59 of section 10 of
//! `docs/nfcp-specification.md` in `nodeflight-fw`, copied from the document.

/// Packet, its CRC and its frame, in hexadecimal.
pub struct Example {
    pub packet: &'static str,
    pub crc: u16,
    pub frame: &'static str,
}

/// Returns the examples with their numbers, in the order of the document.
pub fn numbered() -> impl Iterator<Item = (usize, &'static Example)> {
    (1..).zip(&EXAMPLES).chain((56..).zip(&BOOT_LOADER))
}

/// The examples from E1.
const EXAMPLES: [Example; 48] = [
    // E1. MGMT SESSION_ID request, seq 1, session 0x1234abcd
    Example {
        packet: "02 00 01 12 34 ab cd",
        crc: 0xec7d,
        frame: "02 00 01 12 34 ab cd ec 7d 5d 7e",
    },
    // E2. MGMT SESSION_ID response, first reply of the session
    Example {
        packet: "03 00 01 01 00 80 01 01 14 10 11 12 13 14 15 16 \
                 17 18 19 1a 1b 1c 1d 1e 1f 20 21 22 23 e9 b8 b8 \
                 85 3e 57 8b bf 59 37 cb 75 c4 83 d0 57 89 c3 15 \
                 a1 6b b4 0b ca 02 25 c9 a3 8b a6 ab c1 9e 3a be \
                 1b f9 94 36 1b f2 de a0 45 f8 af 24 c9 cd 62 1a \
                 0f 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 \
                 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 \
                 00",
        crc: 0xc07d,
        frame: "03 00 01 01 00 80 01 01 14 10 11 12 13 14 15 16 \
                 7d 37 18 7d 39 1a 1b 1c 1d 1e 1f 20 21 22 23 e9 \
                 b8 b8 85 3e 57 8b bf 59 37 cb 75 c4 83 d0 57 89 \
                 c3 15 a1 6b b4 0b ca 02 25 c9 a3 8b a6 ab c1 9e \
                 3a be 1b f9 94 36 1b f2 de a0 45 f8 af 24 c9 cd \
                 62 1a 0f 00 00 00 00 00 00 00 00 00 00 00 00 00 \
                 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 \
                 00 00 00 c0 7d 5d 7e",
    },
    // E3. MGMT SESSION_ID request, seq 2, same session
    Example {
        packet: "02 00 02 12 34 ab cd",
        crc: 0x02af,
        frame: "02 00 02 12 34 ab cd 02 af 7e",
    },
    // E4. MGMT SESSION_ID response, refresh
    Example {
        packet: "03 00 02",
        crc: 0x7912,
        frame: "03 00 02 79 12 7e",
    },
    // E5. MGMT SESSION_ID request, seq 3, session 0 (end)
    Example {
        packet: "02 00 03 00 00 00 00",
        crc: 0x8e31,
        frame: "02 00 03 00 00 00 00 8e 31 7e",
    },
    // E6. MGMT SESSION_ID response, end
    Example {
        packet: "03 00 03",
        crc: 0x6933,
        frame: "03 00 03 69 33 7e",
    },
    // E7. MGMT LOG_MESSAGE information packet
    Example {
        packet: "00 01 00 6d 61 69 6e 09 6c 6f 61 64 3a 20 63 6f \
                 6d 70 6c 65 74 65",
        crc: 0xa4b1,
        frame: "00 01 00 6d 61 69 6e 09 6c 6f 61 64 3a 20 63 6f \
                 6d 70 6c 65 74 65 a4 b1 7e",
    },
    // E8. Request of class 63, op 0, seq 4
    Example {
        packet: "fe 00 04",
        crc: 0xb8d7,
        frame: "fe 00 04 b8 d7 7e",
    },
    // E9. MGMT INVALID_CLASS information packet, the reply to E8
    Example {
        packet: "00 02 fe 00 04",
        crc: 0x55bf,
        frame: "00 02 fe 00 04 55 bf 7e",
    },
    // E10. CAP GET_INFO request, seq 5
    Example {
        packet: "06 00 05",
        crc: 0xe205,
        frame: "06 00 05 e2 05 7e",
    },
    // E11. CAP GET_INFO response
    Example {
        packet: "07 00 05 00 a2 00 bf 00 0f 00 d8 6e 6f 64 65 66 \
                 6c 69 67 68 74 2d 73 74 6d 33 32 66 37 32 32 78 \
                 65",
        crc: 0x4aa5,
        frame: "07 00 05 00 a2 00 bf 00 0f 00 d8 6e 6f 64 65 66 \
                 6c 69 67 68 74 2d 73 74 6d 33 32 66 37 32 32 78 \
                 65 4a a5 7e",
    },
    // E12. CAP GET_MODULE request, seq 6, module 2, field 1 (argument), index 0
    Example {
        packet: "06 03 06 00 02 01 00 00",
        crc: 0x0ff0,
        frame: "06 03 06 00 02 01 00 00 0f f0 7e",
    },
    // E13. CAP GET_MODULE response: argument `serial`, required, peripheral of type serial
    Example {
        packet: "07 03 06 00 02 01 00 00 00 00 02 73 65 72 69 61 \
                 6c",
        crc: 0x2bf9,
        frame: "07 03 06 00 02 01 00 00 00 00 02 73 65 72 69 61 \
                 6c 2b f9 7e",
    },
    // E14. STATE GET_LOAD request, seq 7
    Example {
        packet: "12 01 07",
        crc: 0x6ed5,
        frame: "12 01 07 6e d5 7e",
    },
    // E15. STATE GET_LOAD response: stopped at /ext/nf/main.nfnet line 12
    Example {
        packet: "13 01 07 00 02 00 00 00 0c 2f 65 78 74 2f 6e 66 \
                 2f 6d 61 69 6e 2e 6e 66 6e 65 74 00 55 6e 6b 6e \
                 6f 77 6e 20 74 79 70 65 20 66 6f 6f",
        crc: 0xe40e,
        frame: "13 01 07 00 02 00 00 00 0c 2f 65 78 74 2f 6e 66 \
                 2f 6d 61 69 6e 2e 6e 66 6e 65 74 00 55 6e 6b 6e \
                 6f 77 6e 20 74 79 70 65 20 66 6f 6f e4 0e 7e",
    },
    // E16. STATE GET_SCHEDULE request, seq 8, index 0
    Example {
        packet: "12 03 08 00 00",
        crc: 0x72a4,
        frame: "12 03 08 00 00 72 a4 7e",
    },
    // E17. STATE GET_SCHEDULE response: schedule `ctrl`
    Example {
        packet: "13 03 08 00 00 01 00 00 0f a0 00 00 03 e8 00 00 \
                 03 f4 00 00 00 25 00 00 00 34 63 74 72 6c",
        crc: 0xb1f3,
        frame: "13 03 08 00 00 01 00 00 0f a0 00 00 03 e8 00 00 \
                 03 f4 00 00 00 25 00 00 00 34 63 74 72 6c b1 f3 \
                 7e",
    },
    // E18. FILE OPEN request, seq 9, read /int/boot.nfnet
    Example {
        packet: "0a 02 09 00 2f 69 6e 74 2f 62 6f 6f 74 2e 6e 66 \
                 6e 65 74",
        crc: 0x578b,
        frame: "0a 02 09 00 2f 69 6e 74 2f 62 6f 6f 74 2e 6e 66 \
                 6e 65 74 57 8b 7e",
    },
    // E19. FILE OPEN response: 75 bytes
    Example {
        packet: "0b 02 09 00 00 00 00 4b",
        crc: 0x0701,
        frame: "0b 02 09 00 00 00 00 4b 07 01 7e",
    },
    // E20. FILE READ request, seq 10, offset 0, length 112
    Example {
        packet: "0a 03 0a 00 00 00 00 00 70",
        crc: 0xaa34,
        frame: "0a 03 0a 00 00 00 00 00 70 aa 34 7e",
    },
    // E21. FILE READ response: 75 bytes, the end of the file
    Example {
        packet: "0b 03 0a 00 92 ff 92 33 70 65 72 20 73 65 72 5f \
                 75 73 62 20 75 73 62 5f 76 63 70 0a 76 61 72 20 \
                 6e 66 63 70 5f 6c 6f 63 6b 20 62 6f 6f 6c 20 66 \
                 61 6c 73 65 0a 6d 6f 64 20 2d 20 6e 66 63 70 20 \
                 73 65 72 5f 75 73 62 20 40 6e 66 63 70 5f 6c 6f \
                 63 6b 0a",
        crc: 0x763b,
        frame: "0b 03 0a 00 92 ff 92 33 70 65 72 20 73 65 72 5f \
                 75 73 62 20 75 73 62 5f 76 63 70 0a 76 61 72 20 \
                 6e 66 63 70 5f 6c 6f 63 6b 20 62 6f 6f 6c 20 66 \
                 61 6c 73 65 0a 6d 6f 64 20 2d 20 6e 66 63 70 20 \
                 73 65 72 5f 75 73 62 20 40 6e 66 63 70 5f 6c 6f \
                 63 6b 0a 76 3b 7e",
    },
    // E22. FILE WRITE request, seq 11, offset 0, data `sch ctrl 1\n`
    Example {
        packet: "0a 04 0b 00 00 00 00 ee 90 31 70 73 63 68 20 63 \
                 74 72 6c 20 31 0a",
        crc: 0x9d09,
        frame: "0a 04 0b 00 00 00 00 ee 90 31 70 73 63 68 20 63 \
                 74 72 6c 20 31 0a 9d 09 7e",
    },
    // E23. FILE WRITE response
    Example {
        packet: "0b 04 0b 00",
        crc: 0x1e25,
        frame: "0b 04 0b 00 1e 25 7e",
    },
    // E24. FILE RENAME request, seq 12, /ext/nf/main.tmp to /ext/nf/main.nfnet, replacing it
    Example {
        packet: "0a 06 0c 01 2f 65 78 74 2f 6e 66 2f 6d 61 69 6e \
                 2e 74 6d 70 00 2f 65 78 74 2f 6e 66 2f 6d 61 69 \
                 6e 2e 6e 66 6e 65 74",
        crc: 0xcf37,
        frame: "0a 06 0c 01 2f 65 78 74 2f 6e 66 2f 6d 61 69 6e \
                 2e 74 6d 70 00 2f 65 78 74 2f 6e 66 2f 6d 61 69 \
                 6e 2e 6e 66 6e 65 74 cf 37 7e",
    },
    // E25. FILE OPEN request, seq 13, write /int/boot.nfnet
    Example {
        packet: "0a 02 0d 01 2f 69 6e 74 2f 62 6f 6f 74 2e 6e 66 \
                 6e 65 74",
        crc: 0xbc27,
        frame: "0a 02 0d 01 2f 69 6e 74 2f 62 6f 6f 74 2e 6e 66 \
                 6e 65 74 bc 27 7e",
    },
    // E26. FILE OPEN response: READ_ONLY
    Example {
        packet: "0b 02 0d 04",
        crc: 0x46a7,
        frame: "0b 02 0d 04 46 a7 7e",
    },
    // E27. PARAM SET request, seq 14, `kp` float 1.5
    Example {
        packet: "16 03 0e 01 3f c0 00 00 6b 70",
        crc: 0x9c6d,
        frame: "16 03 0e 01 3f c0 00 00 6b 70 9c 6d 7e",
    },
    // E28. PARAM SET response: `kp` is 1.5
    Example {
        packet: "17 03 0e 00 01 3f c0 00 00",
        crc: 0x6c09,
        frame: "7d 37 03 0e 00 01 3f c0 00 00 6c 09 7e",
    },
    // E29. PARAM SET request, seq 15, `count` int −7
    Example {
        packet: "16 03 0f 03 ff ff ff f9 63 6f 75 6e 74",
        crc: 0x9d1d,
        frame: "16 03 0f 03 ff ff ff f9 63 6f 75 6e 74 9d 1d 7e",
    },
    // E30. PARAM SET response: RANGE
    Example {
        packet: "17 03 0f 08",
        crc: 0x82ec,
        frame: "7d 37 03 0f 08 82 ec 7e",
    },
    // E31. MGMT RESET request, seq 16
    Example {
        packet: "02 04 10",
        crc: 0xb095,
        frame: "02 04 10 b0 95 7e",
    },
    // E32. MGMT RESET response: the device restarts
    Example {
        packet: "03 04 10 00",
        crc: 0x446f,
        frame: "03 04 10 00 44 6f 7e",
    },
    // E33. MGMT RESET response: no session
    Example {
        packet: "03 04 10 01",
        crc: 0x544e,
        frame: "03 04 10 01 54 4e 7e",
    },
    // E34. FILE CHECKSUM request, seq 17, offset 0, length 65536, /int/boot.nfnet
    Example {
        packet: "0a 09 11 00 00 00 00 00 01 00 00 2f 69 6e 74 2f \
                 62 6f 6f 74 2e 6e 66 6e 65 74",
        crc: 0xb862,
        frame: "0a 09 11 00 00 00 00 00 01 00 00 2f 69 6e 74 2f \
                 62 6f 6f 74 2e 6e 66 6e 65 74 b8 62 7e",
    },
    // E35. FILE CHECKSUM response: 75 bytes covered, the whole file
    Example {
        packet: "0b 09 11 00 00 00 00 4b 92 ff 92 33",
        crc: 0xfe99,
        frame: "0b 09 11 00 00 00 00 4b 92 ff 92 33 fe 99 7e",
    },
    // E36. FILE EXPORT request, seq 18, volume ext
    Example {
        packet: "0a 0a 12 65 78 74",
        crc: 0xf91b,
        frame: "0a 0a 12 65 78 74 f9 1b 7e",
    },
    // E37. FILE EXPORT response
    Example {
        packet: "0b 0a 12 00",
        crc: 0xbccf,
        frame: "0b 0a 12 00 bc cf 7e",
    },
    // E38. MONITOR LIST request, seq 19, index 0
    Example {
        packet: "0e 00 13 00",
        crc: 0xf47a,
        frame: "0e 00 13 00 f4 7a 7e",
    },
    // E39. MONITOR LIST response: `mon_fast`, free
    Example {
        packet: "0f 00 13 00 02 10 00 00 20 00 00 6d 6f 6e 5f 66 \
                 61 73 74",
        crc: 0x5804,
        frame: "0f 00 13 00 02 10 00 00 20 00 00 6d 6f 6e 5f 66 \
                 61 73 74 58 04 7e",
    },
    // E40. MONITOR OPEN request, seq 20, monitor 0, every 2nd run of `fast`
    Example {
        packet: "0e 01 14 00 00 02 66 61 73 74",
        crc: 0x1584,
        frame: "0e 01 14 00 00 02 66 61 73 74 15 84 7e",
    },
    // E41. MONITOR OPEN response: 8 kHz
    Example {
        packet: "0f 01 14 00 39 03 12 6f",
        crc: 0x0310,
        frame: "0f 01 14 00 39 03 12 6f 03 10 7e",
    },
    // E42. MONITOR SET_CHANNEL request, seq 21, monitor 0, channel 0, `gyro.gyro_x`
    Example {
        packet: "0e 02 15 00 00 67 79 72 6f 2e 67 79 72 6f 5f 78",
        crc: 0x5f0b,
        frame: "0e 02 15 00 00 67 79 72 6f 2e 67 79 72 6f 5f 78 \
                 5f 0b 7e",
    },
    // E43. MONITOR SET_CHANNEL response: float
    Example {
        packet: "0f 02 15 00 01",
        crc: 0x3023,
        frame: "0f 02 15 00 01 30 23 7e",
    },
    // E44. MONITOR START request, seq 23, monitor 0, 2 channels
    Example {
        packet: "0e 03 17 00 02",
        crc: 0xb2c5,
        frame: "0e 03 7d 37 00 02 b2 c5 7e",
    },
    // E45. MONITOR START response
    Example {
        packet: "0f 03 17 00",
        crc: 0x175a,
        frame: "0f 03 7d 37 00 7d 37 5a 7e",
    },
    // E46. MONITOR FRAME information packet: samples 1000 and 1001 of monitor 0
    Example {
        packet: "0c 05 00 00 00 03 e8 00 00 00 fa 3f c0 00 00 00 \
                 00 00 01 00 00 00 fb bf 00 00 00 00 00 00 00",
        crc: 0x5d00,
        frame: "0c 05 00 00 00 03 e8 00 00 00 fa 3f c0 00 00 00 \
                 00 00 01 00 00 00 fb bf 00 00 00 00 00 00 00 5d \
                 00 7e",
    },
    // E47. MONITOR STOP request, seq 24, monitor 0
    Example {
        packet: "0e 04 18 00",
        crc: 0xf440,
        frame: "0e 04 18 00 f4 40 7e",
    },
    // E48. MONITOR STOP response
    Example {
        packet: "0f 04 18 00",
        crc: 0x82f4,
        frame: "0f 04 18 00 82 f4 7e",
    },
];

/// The examples from E56.
const BOOT_LOADER: [Example; 4] = [
    // E56. MGMT BOOTLOADER request, seq 28
    Example {
        packet: "02 05 1c",
        crc: 0x4228,
        frame: "02 05 1c 42 28 7e",
    },
    // E57. MGMT BOOTLOADER response, the device restarts
    Example {
        packet: "03 05 1c 00",
        crc: 0x3632,
        frame: "03 05 1c 00 36 32 7e",
    },
    // E58. MGMT BOOTLOADER response, not supported
    Example {
        packet: "03 05 1c 03",
        crc: 0x0651,
        frame: "03 05 1c 03 06 51 7e",
    },
    // E59. Rejection of E56 by a firmware without the operation
    Example {
        packet: "00 03 02 05 1c",
        crc: 0xd9f4,
        frame: "00 03 02 05 1c d9 f4 7e",
    },
];
