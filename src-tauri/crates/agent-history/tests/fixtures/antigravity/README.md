# Editing the Antigravity fixtures

Run `python3 fixture_wire.py` in this directory. It prints the SQL literal for each named row and column and the complete hex for `summary-map.hex`. Change the synthetic values in that recipe, copy the labeled result to its matching fixture, then run the adapter test. A metadata change affects both `steps.metadata` and the embedded metadata in `step_payload`. The run-time tests use the committed bytes. They require neither Python nor a protobuf compiler.

The original bytes were serialized with the shipped Go file descriptors, independently of the Rust adapter. The recipe reproduces them with protobuf varints and length-delimited fields. Fields repeat in wire order. SQL indices, enum values and native IDs are deliberately independent.

| Message              | Field map for these fixtures                                                                                                                |
| -------------------- | ------------------------------------------------------------------------------------------------------------------------------------------- |
| Step                 | 1 type, 4 status (3 means done), 5 metadata, 19 user input, 20 planner response, 30 checkpoint, 140 generic execution, 143 child invocation |
| StepMetadata         | 1 timestamp (1 seconds, 2 nanos), 3 producer (4 explicit user, 2 model), 4 executed call                                                    |
| UserInput            | 2 response, repeated 3 text/scope item (1 text), repeated 9 media (1 MIME, 5 URI)                                                           |
| PlannerResponse      | 1 response, 3 thinking, 6 message ID, repeated 7 call (1 ID, 2 name, 3 argument JSON)                                                       |
| Other steps          | Generic execution 2 result → 1 text. Child invocation 10 result → 1 child UUID. Checkpoint 5 summary.                                       |
| Trajectory metadata  | Repeated 1 workspace → 1 workspace URI, 2 created timestamp, 5 parent cascade                                                               |
| Trajectory reference | 2 step index, 5 reference type (2 fork, 6 subagent fork), 6 target cascade                                                                  |
| Cascade summary      | 1 title, 2 step count, 3 update timestamp, 7 creation timestamp                                                                             |
| Summary map          | Repeated 1 entry (1 cascade ID, 2 summary), repeated 2 file-time entry (1 cascade ID, 2 integer time)                                       |
