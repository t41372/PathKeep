-- Both title-bearing protobuf summaries use synthetic January UTC timestamps.
PRAGMA user_version=3;
CREATE TABLE conversation_summaries(conversation_id TEXT PRIMARY KEY, title TEXT, step_count INTEGER, raw_summary BLOB);
INSERT INTO conversation_summaries VALUES ('10000000-0000-4000-8000-000000000001','',5,x'0a0e4f7263686172642073757276657910051a06088095dcca063a060880f2d6ca06');
INSERT INTO conversation_summaries VALUES ('10000000-0000-4000-8000-000000000003','',12,x'0a0f50726576696f757320737572766579100c1a06088095dcca063a060880f2d6ca06');
