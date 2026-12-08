-- Profile PINs and content-rating limits (per profile; a user-wide limit lives in
-- users.permissions.maxRating). tachyon_rating_age() turns a rating into the minimum age it
-- is meant for, across the US film and TV, Australian, UK and common European systems.

ALTER TABLE profiles ADD COLUMN pin_hash TEXT;
ALTER TABLE profiles ADD COLUMN max_rating TEXT;

CREATE OR REPLACE FUNCTION tachyon_rating_age(rating TEXT) RETURNS INTEGER
LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
    SELECT CASE upper(trim(regexp_replace(coalesce(rating, ''), '^[A-Za-z]{2}/', '')))
        WHEN '' THEN NULL
        -- US film
        WHEN 'G' THEN 0 WHEN 'PG' THEN 8 WHEN 'PG-13' THEN 13 WHEN 'R' THEN 17 WHEN 'NC-17' THEN 18
        -- US TV
        WHEN 'TV-Y' THEN 0 WHEN 'TV-Y7' THEN 7 WHEN 'TV-Y7-FV' THEN 7 WHEN 'TV-G' THEN 0
        WHEN 'TV-PG' THEN 8 WHEN 'TV-14' THEN 14 WHEN 'TV-MA' THEN 17
        -- Australia
        WHEN 'C' THEN 0 WHEN 'P' THEN 0 WHEN 'M' THEN 15 WHEN 'MA15+' THEN 15 WHEN 'MA' THEN 15
        WHEN 'AV15+' THEN 15 WHEN 'R18+' THEN 18 WHEN 'X18+' THEN 18 WHEN 'E' THEN 0
        -- UK
        WHEN 'U' THEN 0 WHEN 'UC' THEN 0 WHEN '12' THEN 12 WHEN '12A' THEN 12 WHEN '15' THEN 15
        WHEN '18' THEN 18 WHEN 'R18' THEN 18
        -- common numeric ratings (DE FSK, FR, NL, ...)
        WHEN '0' THEN 0 WHEN '6' THEN 6 WHEN '7' THEN 7 WHEN '9' THEN 9 WHEN '10' THEN 10
        WHEN '11' THEN 11 WHEN '13' THEN 13 WHEN '14' THEN 14 WHEN '16' THEN 16
        WHEN 'FSK 0' THEN 0 WHEN 'FSK 6' THEN 6 WHEN 'FSK 12' THEN 12 WHEN 'FSK 16' THEN 16 WHEN 'FSK 18' THEN 18
        -- not rated: treated as adult content when a limit is set
        WHEN 'NR' THEN 18 WHEN 'UNRATED' THEN 18 WHEN 'NOT RATED' THEN 18
        ELSE 18
    END
$$;
