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

//! Example packets E1 to E61 of section 10 of `docs/nfcp-specification.md` in
//! `nodeflight-fw`, copied from the document.

/// Packet, its CRC and its frame, in hexadecimal.
pub struct Example {
    pub packet: &'static str,
    pub crc: u16,
    pub frame: &'static str,
}

/// Returns the examples with their numbers, in the order of the document.
pub fn numbered() -> impl Iterator<Item = (usize, &'static Example)> {
    (1..).zip(&EXAMPLES)
}

/// The examples from E1.
const EXAMPLES: [Example; 61] = [
    // E1. MGMT SESSION_ID request, seq 1, session 0x1234abcd
    Example {
        packet: "02 00 01 12 34 ab cd",
        crc: 0x1db3,
        frame: "02 00 01 12 34 ab cd 1d b3 7e",
    },
    // E2. MGMT SESSION_ID response, first reply of the session
    Example {
        packet: "03 00 01 01 00 80 01 05 14 00 01 10 11 12 13 14 \
                 15 16 17 18 19 1a 1b 1c 1d 1e 1f 20 21 22 23 e9 \
                 b8 b8 85 3e 57 8b bf 59 37 cb 75 c4 83 d0 57 89 \
                 c3 15 a1 6b b4 0b ca 02 25 c9 a3 8b a6 ab c1 9e \
                 3a be 1b f9 94 36 1b f2 de a0 45 f8 af 24 c9 cd \
                 62 1a 0f e3 b0 c4 42 98 fc 1c 14 9a fb f4 c8 99 \
                 6f b9 24 27 ae 41 e4 64 9b 93 4c a4 95 99 1b 78 \
                 52 b8 55",
        crc: 0x38f3,
        frame: "03 00 01 01 00 80 01 05 14 00 01 10 11 12 13 14 \
                 15 16 7d 37 18 7d 39 1a 1b 1c 1d 1e 1f 20 21 22 \
                 23 e9 b8 b8 85 3e 57 8b bf 59 37 cb 75 c4 83 d0 \
                 57 89 c3 15 a1 6b b4 0b ca 02 25 c9 a3 8b a6 ab \
                 c1 9e 3a be 1b f9 94 36 1b f2 de a0 45 f8 af 24 \
                 c9 cd 62 1a 0f e3 b0 c4 42 98 fc 1c 14 9a fb f4 \
                 c8 99 6f b9 24 27 ae 41 e4 64 9b 93 4c a4 95 99 \
                 1b 78 52 b8 55 38 f3 7e",
    },
    // E3. MGMT SESSION_ID request, seq 2, same session
    Example {
        packet: "02 00 02 12 34 ab cd",
        crc: 0xf361,
        frame: "02 00 02 12 34 ab cd f3 61 7e",
    },
    // E4. MGMT SESSION_ID response, refresh
    Example {
        packet: "03 00 02",
        crc: 0xb58e,
        frame: "03 00 02 b5 8e 7e",
    },
    // E5. MGMT SESSION_ID request, seq 3, session 0 (end)
    Example {
        packet: "02 00 03 00 00 00 00",
        crc: 0x7fff,
        frame: "02 00 03 00 00 00 00 7f ff 7e",
    },
    // E6. MGMT SESSION_ID response, end
    Example {
        packet: "03 00 03",
        crc: 0xa5af,
        frame: "03 00 03 a5 af 7e",
    },
    // E7. MGMT LOG_MESSAGE information packet
    Example {
        packet: "00 01 00 6d 61 69 6e 09 6c 6f 61 64 3a 20 63 6f \
                 6d 70 6c 65 74 65",
        crc: 0x3b05,
        frame: "00 01 00 6d 61 69 6e 09 6c 6f 61 64 3a 20 63 6f \
                 6d 70 6c 65 74 65 3b 05 7e",
    },
    // E8. Request of class 63, op 0, seq 4
    Example {
        packet: "fe 00 04",
        crc: 0x744b,
        frame: "fe 00 04 74 4b 7e",
    },
    // E9. MGMT INVALID_CLASS information packet, the reply to E8
    Example {
        packet: "00 02 fe 00 04",
        crc: 0x44b3,
        frame: "00 02 fe 00 04 44 b3 7e",
    },
    // E10. CAP GET_INFO request, seq 5
    Example {
        packet: "06 00 05",
        crc: 0x2e99,
        frame: "06 00 05 2e 99 7e",
    },
    // E11. CAP GET_INFO response
    Example {
        packet: "07 00 05 00 a2 00 bf 00 0f 00 d8 6e 6f 64 65 66 \
                 6c 69 67 68 74 2d 73 74 6d 33 32 66 37 32 32 78 \
                 65",
        crc: 0xf99b,
        frame: "07 00 05 00 a2 00 bf 00 0f 00 d8 6e 6f 64 65 66 \
                 6c 69 67 68 74 2d 73 74 6d 33 32 66 37 32 32 78 \
                 65 f9 9b 7e",
    },
    // E12. CAP GET_MODULE request, seq 6, module 2, field 1 (argument), index 0
    Example {
        packet: "06 03 06 00 02 01 00 00",
        crc: 0x3ece,
        frame: "06 03 06 00 02 01 00 00 3e ce 7e",
    },
    // E13. CAP GET_MODULE response: argument `serial`, required, peripheral of type serial
    Example {
        packet: "07 03 06 00 02 01 00 00 00 00 02 73 65 72 69 61 \
                 6c",
        crc: 0xec15,
        frame: "07 03 06 00 02 01 00 00 00 00 02 73 65 72 69 61 \
                 6c ec 15 7e",
    },
    // E14. STATE GET_LOAD request, seq 7
    Example {
        packet: "12 01 07",
        crc: 0xa249,
        frame: "12 01 07 a2 49 7e",
    },
    // E15. STATE GET_LOAD response: stopped at /ext/nf/main.nfnet line 12, after one started stage
    Example {
        packet: "13 01 07 00 02 00 01 00 00 00 0c 2f 65 78 74 2f \
                 6e 66 2f 6d 61 69 6e 2e 6e 66 6e 65 74 00 55 6e \
                 6b 6e 6f 77 6e 20 74 79 70 65 20 66 6f 6f",
        crc: 0x6a0c,
        frame: "13 01 07 00 02 00 01 00 00 00 0c 2f 65 78 74 2f \
                 6e 66 2f 6d 61 69 6e 2e 6e 66 6e 65 74 00 55 6e \
                 6b 6e 6f 77 6e 20 74 79 70 65 20 66 6f 6f 6a 0c \
                 7e",
    },
    // E16. STATE GET_SCHEDULE request, seq 8, index 0
    Example {
        packet: "12 03 08 00 00",
        crc: 0x63a8,
        frame: "12 03 08 00 00 63 a8 7e",
    },
    // E17. STATE GET_SCHEDULE response: schedule `ctrl`
    Example {
        packet: "13 03 08 00 00 01 00 00 0f a0 00 00 03 e8 00 00 \
                 03 f4 00 00 00 25 00 00 00 34 63 74 72 6c",
        crc: 0x9bb6,
        frame: "13 03 08 00 00 01 00 00 0f a0 00 00 03 e8 00 00 \
                 03 f4 00 00 00 25 00 00 00 34 63 74 72 6c 9b b6 \
                 7e",
    },
    // E18. FILE OPEN request, seq 9, read /int/boot.nfnet
    Example {
        packet: "0a 02 09 00 2f 69 6e 74 2f 62 6f 6f 74 2e 6e 66 \
                 6e 65 74",
        crc: 0xe4ea,
        frame: "0a 02 09 00 2f 69 6e 74 2f 62 6f 6f 74 2e 6e 66 \
                 6e 65 74 e4 ea 7e",
    },
    // E19. FILE OPEN response: 75 bytes
    Example {
        packet: "0b 02 09 00 00 00 00 4b",
        crc: 0x363f,
        frame: "0b 02 09 00 00 00 00 4b 36 3f 7e",
    },
    // E20. FILE READ request, seq 10, offset 0, length 112
    Example {
        packet: "0a 03 0a 00 00 00 00 00 70",
        crc: 0xb246,
        frame: "0a 03 0a 00 00 00 00 00 70 b2 46 7e",
    },
    // E21. FILE READ response: 75 bytes, the end of the file
    Example {
        packet: "0b 03 0a 00 92 ff 92 33 70 65 72 20 73 65 72 5f \
                 75 73 62 20 75 73 62 5f 76 63 70 0a 76 61 72 20 \
                 6e 66 63 70 5f 6c 6f 63 6b 20 62 6f 6f 6c 20 66 \
                 61 6c 73 65 0a 6d 6f 64 20 2d 20 6e 66 63 70 20 \
                 73 65 72 5f 75 73 62 20 40 6e 66 63 70 5f 6c 6f \
                 63 6b 0a",
        crc: 0x1e88,
        frame: "0b 03 0a 00 92 ff 92 33 70 65 72 20 73 65 72 5f \
                 75 73 62 20 75 73 62 5f 76 63 70 0a 76 61 72 20 \
                 6e 66 63 70 5f 6c 6f 63 6b 20 62 6f 6f 6c 20 66 \
                 61 6c 73 65 0a 6d 6f 64 20 2d 20 6e 66 63 70 20 \
                 73 65 72 5f 75 73 62 20 40 6e 66 63 70 5f 6c 6f \
                 63 6b 0a 1e 88 7e",
    },
    // E22. FILE WRITE request, seq 11, offset 0, data `sch ctrl 1\n`
    Example {
        packet: "0a 04 0b 00 00 00 00 ee 90 31 70 73 63 68 20 63 \
                 74 72 6c 20 31 0a",
        crc: 0x02bd,
        frame: "0a 04 0b 00 00 00 00 ee 90 31 70 73 63 68 20 63 \
                 74 72 6c 20 31 0a 02 bd 7e",
    },
    // E23. FILE WRITE response
    Example {
        packet: "0b 04 0b 00",
        crc: 0x9ae5,
        frame: "0b 04 0b 00 9a e5 7e",
    },
    // E24. FILE RENAME request, seq 12, /ext/nf/main.tmp to /ext/nf/main.nfnet, replacing it
    Example {
        packet: "0a 06 0c 01 2f 65 78 74 2f 6e 66 2f 6d 61 69 6e \
                 2e 74 6d 70 00 2f 65 78 74 2f 6e 66 2f 6d 61 69 \
                 6e 2e 6e 66 6e 65 74",
        crc: 0x393d,
        frame: "0a 06 0c 01 2f 65 78 74 2f 6e 66 2f 6d 61 69 6e \
                 2e 74 6d 70 00 2f 65 78 74 2f 6e 66 2f 6d 61 69 \
                 6e 2e 6e 66 6e 65 74 39 3d 7e",
    },
    // E25. FILE OPEN request, seq 13, write /int/boot.nfnet
    Example {
        packet: "0a 02 0d 01 2f 69 6e 74 2f 62 6f 6f 74 2e 6e 66 \
                 6e 65 74",
        crc: 0x0f46,
        frame: "0a 02 0d 01 2f 69 6e 74 2f 62 6f 6f 74 2e 6e 66 \
                 6e 65 74 0f 46 7e",
    },
    // E26. FILE OPEN response: READ_ONLY
    Example {
        packet: "0b 02 0d 04",
        crc: 0xc267,
        frame: "0b 02 0d 04 c2 67 7e",
    },
    // E27. PARAM SET request, seq 14, `kp` float 1.5
    Example {
        packet: "16 03 0e 01 3f c0 00 00 6b 70",
        crc: 0x7d54,
        frame: "16 03 0e 01 3f c0 00 00 6b 70 7d 5d 54 7e",
    },
    // E28. PARAM SET response: `kp` is 1.5
    Example {
        packet: "17 03 0e 00 01 3f c0 00 00",
        crc: 0x747b,
        frame: "7d 37 03 0e 00 01 3f c0 00 00 74 7b 7e",
    },
    // E29. PARAM SET request, seq 15, `count` int −7
    Example {
        packet: "16 03 0f 03 ff ff ff f9 63 6f 75 6e 74",
        crc: 0xb511,
        frame: "16 03 0f 03 ff ff ff f9 63 6f 75 6e 74 b5 11 7e",
    },
    // E30. PARAM SET response: RANGE
    Example {
        packet: "17 03 0f 08",
        crc: 0x062c,
        frame: "7d 37 03 0f 08 06 2c 7e",
    },
    // E31. MGMT RESET request, seq 16
    Example {
        packet: "02 04 10",
        crc: 0x7c09,
        frame: "02 04 10 7c 09 7e",
    },
    // E32. MGMT RESET response: the device restarts
    Example {
        packet: "03 04 10 00",
        crc: 0xc0af,
        frame: "03 04 10 00 c0 af 7e",
    },
    // E33. MGMT RESET response: no session
    Example {
        packet: "03 04 10 01",
        crc: 0xd08e,
        frame: "03 04 10 01 d0 8e 7e",
    },
    // E34. FILE CHECKSUM request, seq 17, offset 0, length 65536, /int/boot.nfnet
    Example {
        packet: "0a 09 11 00 00 00 00 00 01 00 00 2f 69 6e 74 2f \
                 62 6f 6f 74 2e 6e 66 6e 65 74",
        crc: 0x882c,
        frame: "0a 09 11 00 00 00 00 00 01 00 00 2f 69 6e 74 2f \
                 62 6f 6f 74 2e 6e 66 6e 65 74 88 2c 7e",
    },
    // E35. FILE CHECKSUM response: 75 bytes covered, the whole file
    Example {
        packet: "0b 09 11 00 00 00 00 4b 92 ff 92 33",
        crc: 0x7a60,
        frame: "0b 09 11 00 00 00 00 4b 92 ff 92 33 7a 60 7e",
    },
    // E36. FILE EXPORT request, seq 18, volume ext
    Example {
        packet: "0a 0a 12 65 78 74",
        crc: 0xf70b,
        frame: "0a 0a 12 65 78 74 f7 0b 7e",
    },
    // E37. FILE EXPORT response
    Example {
        packet: "0b 0a 12 00",
        crc: 0x380f,
        frame: "0b 0a 12 00 38 0f 7e",
    },
    // E38. MONITOR LIST request, seq 19, index 0
    Example {
        packet: "0e 00 13 00",
        crc: 0x70ba,
        frame: "0e 00 13 00 70 ba 7e",
    },
    // E39. MONITOR LIST response: `mon_fast`, free
    Example {
        packet: "0f 00 13 00 02 10 00 00 20 00 00 6d 6f 6e 5f 66 \
                 61 73 74",
        crc: 0xeb65,
        frame: "0f 00 13 00 02 10 00 00 20 00 00 6d 6f 6e 5f 66 \
                 61 73 74 eb 65 7e",
    },
    // E40. MONITOR OPEN request, seq 20, monitor 0, every 2nd run of `fast`
    Example {
        packet: "0e 01 14 00 00 02 66 61 73 74",
        crc: 0xf4bd,
        frame: "0e 01 14 00 00 02 66 61 73 74 f4 bd 7e",
    },
    // E41. MONITOR OPEN response: 8 kHz
    Example {
        packet: "0f 01 14 00 39 03 12 6f",
        crc: 0x322e,
        frame: "0f 01 14 00 39 03 12 6f 32 2e 7e",
    },
    // E42. MONITOR SET_CHANNEL request, seq 21, monitor 0, channel 0, `gyro.gyro_x`
    Example {
        packet: "0e 02 15 00 00 67 79 72 6f 2e 67 79 72 6f 5f 78",
        crc: 0x3501,
        frame: "0e 02 15 00 00 67 79 72 6f 2e 67 79 72 6f 5f 78 \
                 35 01 7e",
    },
    // E43. MONITOR SET_CHANNEL response: float
    Example {
        packet: "0f 02 15 00 01",
        crc: 0x212f,
        frame: "0f 02 15 00 01 21 2f 7e",
    },
    // E44. MONITOR START request, seq 23, monitor 0, 2 channels
    Example {
        packet: "0e 03 17 00 02",
        crc: 0xa3c9,
        frame: "0e 03 7d 37 00 02 a3 c9 7e",
    },
    // E45. MONITOR START response
    Example {
        packet: "0f 03 17 00",
        crc: 0x939a,
        frame: "0f 03 7d 37 00 93 9a 7e",
    },
    // E46. MONITOR FRAME information packet: samples 1000 and 1001 of monitor 0
    Example {
        packet: "0c 05 00 00 00 03 e8 00 00 00 fa 3f c0 00 00 00 \
                 00 00 01 00 00 00 fb bf 00 00 00 00 00 00 00",
        crc: 0x9d28,
        frame: "0c 05 00 00 00 03 e8 00 00 00 fa 3f c0 00 00 00 \
                 00 00 01 00 00 00 fb bf 00 00 00 00 00 00 00 9d \
                 28 7e",
    },
    // E47. MONITOR STOP request, seq 24, monitor 0
    Example {
        packet: "0e 04 18 00",
        crc: 0x7080,
        frame: "0e 04 18 00 70 80 7e",
    },
    // E48. MONITOR STOP response
    Example {
        packet: "0f 04 18 00",
        crc: 0x0634,
        frame: "0f 04 18 00 06 34 7e",
    },
    // E49. SIM SET_INPUT request, seq 25, `setpoint` 1.0
    Example {
        packet: "1a 02 19 3f 80 00 00 73 65 74 70 6f 69 6e 74",
        crc: 0x75ac,
        frame: "1a 02 7d 39 3f 80 00 00 73 65 74 70 6f 69 6e 74 \
                 75 ac 7e",
    },
    // E50. SIM SET_INPUT response
    Example {
        packet: "1b 02 19 00",
        crc: 0x56f3,
        frame: "1b 02 7d 39 00 56 f3 7e",
    },
    // E51. SIM RUN_UNTIL request, seq 26, to 2.5 s
    Example {
        packet: "1a 01 1a 00 00 00 00 00 26 25 a0",
        crc: 0x28b3,
        frame: "1a 01 1a 00 00 00 00 00 26 25 a0 28 b3 7e",
    },
    // E52. SIM RUN_UNTIL response: the simulation runs
    Example {
        packet: "1b 01 1a 00",
        crc: 0x5af0,
        frame: "1b 01 1a 00 5a f0 7e",
    },
    // E53. SIM REACHED information packet: 2.5 s
    Example {
        packet: "18 03 00 00 00 00 00 26 25 a0",
        crc: 0x6a3f,
        frame: "18 03 00 00 00 00 00 26 25 a0 6a 3f 7e",
    },
    // E54. SIM GET_STATE request, seq 27
    Example {
        packet: "1a 00 1b",
        crc: 0xeb64,
        frame: "1a 00 1b eb 64 7e",
    },
    // E55. SIM GET_STATE response: 2.5 s, not running
    Example {
        packet: "1b 00 1b 00 00 00 00 00 00 26 25 a0 00",
        crc: 0x1591,
        frame: "1b 00 1b 00 00 00 00 00 00 26 25 a0 00 15 91 7e",
    },
    // E56. MGMT BOOTLOADER request, seq 28
    Example {
        packet: "02 05 1c",
        crc: 0x8eb4,
        frame: "02 05 1c 8e b4 7e",
    },
    // E57. MGMT BOOTLOADER response: the boot loader starts
    Example {
        packet: "03 05 1c 00",
        crc: 0xb2f2,
        frame: "03 05 1c 00 b2 f2 7e",
    },
    // E58. MGMT BOOTLOADER response: not supported
    Example {
        packet: "03 05 1c 03",
        crc: 0x8291,
        frame: "03 05 1c 03 82 91 7e",
    },
    // E59. MGMT INVALID_OPERATION information packet, the reply of an older firmware to E56
    Example {
        packet: "00 03 02 05 1c",
        crc: 0xc8f8,
        frame: "00 03 02 05 1c c8 f8 7e",
    },
    // E60. SIM SET_INPUT_BOOL request, seq 29, `arm` true
    Example {
        packet: "1a 04 1d 00 00 00 01 61 72 6d",
        crc: 0x1f8e,
        frame: "1a 04 1d 00 00 00 01 61 72 6d 1f 8e 7e",
    },
    // E61. SIM SET_INPUT_BOOL response
    Example {
        packet: "1b 04 1d 00",
        crc: 0x2897,
        frame: "1b 04 1d 00 28 97 7e",
    },
];
