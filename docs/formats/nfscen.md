# Scenario, `.nfscen`

A test bench of a project, for simulation. The format is not designed.

The format node is `nodeflight-scenario version=1`. Tools check the KDL
subset, the format node and its version, and accept every other node.
`nfutil fmt` treats the file as described in
[Formats of nodeflight-fw and scenarios](common.md#formats-of-nodeflight-fw-and-scenarios).
A project does not refer to scenarios, and `nfbuild` does not read them.
