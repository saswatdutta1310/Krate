-- Verify that no license key is reserved or issued to more than one active seat or order.
SELECT
    COUNT(*) FILTER (WHERE seat_count > 1) AS keys_with_multiple_seats,
    COUNT(*) FILTER (WHERE issued_count > 1) AS keys_issued_multiple_times
FROM (
    SELECT
        lk.id,
        (SELECT COUNT(*) FROM crate_seats cs WHERE cs.license_key_id = lk.id) AS seat_count,
        (SELECT COUNT(*) FROM inventory_ledger il WHERE il.license_key_id = lk.id AND il.reason = 'KEY_ISSUED') AS issued_count
    FROM license_keys lk
) checks;
