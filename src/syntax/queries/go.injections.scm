; SQL in a Go string: the queries that sqlc generates (`-- name: X :one`),
; and strings that start as an SQL statement. The keywords must be in
; capitals, so that a message such as "UPDATE failed" is not SQL.

([
  (raw_string_literal (raw_string_literal_content) @injection.content)
  (interpreted_string_literal . (interpreted_string_literal_content) @injection.content .)
 ]
 (#match? @injection.content "^\\s*(-- |SELECT\\s|INSERT INTO\\s|UPDATE\\s+\\w+\\s+(SET|set)\\b|DELETE FROM\\s|WITH\\s+(RECURSIVE\\s+)?\\w+\\s+AS\\b|CREATE (TABLE|VIEW|INDEX|UNIQUE INDEX)\\s|ALTER TABLE\\s|DROP TABLE\\s)")
 (#set! injection.language "sql"))
