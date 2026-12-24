-- Sol Supabase Sync v1 Schema, Storage Buckets, RLS Policies & RPCs
-- Features:
--   - GitHub OAuth via Supabase Auth (PKCE)
--   - Per-device local sync switches (no account-wide policy overwrite)
--   - Scope isolation: 'global' (cross-device) and 'device:<device_id>' (single-device)
--   - Conflict-free convergence: LWW by default + optimistic conflict detection for Markdown notes
--   - Per-user content-addressed plugin packages (installations + sol-plugin-packages bucket)
--   - Clipboard history & files (clipboard + sol-clipboard-blobs bucket, <= 1 MiB)
--   - 1 GiB server-enforced storage quota with automatic tombstone eviction
--   - Automatic unpinned clipboard TTL (30 days / 500 items) & 90-day tombstone GC
--   - Device adoption (import config from a previous/reinstalled device) & device removal

-- 1. Core tables
CREATE TABLE public.sync_cursors (
    user_id UUID PRIMARY KEY REFERENCES auth.users(id) ON DELETE CASCADE,
    seq BIGINT NOT NULL DEFAULT 0 CHECK (seq >= 0),
    min_seq BIGINT NOT NULL DEFAULT 0 CHECK (min_seq >= 0),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE public.sync_devices (
    user_id UUID NOT NULL REFERENCES auth.users(id) ON DELETE CASCADE,
    device_id TEXT NOT NULL CHECK (length(device_id) BETWEEN 1 AND 128),
    name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 256),
    platform TEXT NOT NULL CHECK (length(platform) BETWEEN 1 AND 64),
    version TEXT NOT NULL CHECK (length(version) BETWEEN 1 AND 64),
    last_seen_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, device_id)
);

CREATE TABLE public.sync_records (
    user_id UUID NOT NULL REFERENCES auth.users(id) ON DELETE CASCADE,
    scope TEXT NOT NULL CHECK (
        scope = 'global'
        OR scope ~ '^device:[A-Za-z0-9_.:-]{1,128}$'
    ),
    area TEXT NOT NULL CHECK (area IN ('preferences', 'installations', 'options', 'entries', 'clipboard')),
    record_key TEXT NOT NULL CHECK (length(record_key) BETWEEN 1 AND 512),
    seq BIGINT NOT NULL CHECK (seq > 0),
    deleted BOOLEAN NOT NULL DEFAULT false,
    value JSONB,
    byte_size INTEGER NOT NULL DEFAULT 0 CHECK (
        byte_size >= 0
        AND byte_size <= 8388608
        AND (area <> 'clipboard' OR byte_size <= 1048576)
    ),
    client_updated_at BIGINT NOT NULL DEFAULT 0 CHECK (client_updated_at >= 0),
    updated_by_device TEXT CHECK (updated_by_device IS NULL OR length(updated_by_device) <= 128),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, scope, area, record_key)
);

CREATE INDEX sync_records_user_seq_idx
    ON public.sync_records (user_id, seq);

CREATE INDEX sync_records_user_scope_area_idx
    ON public.sync_records (user_id, scope, area);

CREATE INDEX sync_records_user_area_updated_idx
    ON public.sync_records (user_id, area, updated_at);

-- Per-user content-addressed plugin packages (isolated per user, deduplicated across a user's devices)
CREATE TABLE public.sync_plugin_packages (
    user_id UUID NOT NULL REFERENCES auth.users(id) ON DELETE CASCADE,
    sha256 TEXT NOT NULL CHECK (sha256 ~ '^[0-9a-f]{64}$'),
    plugin_id TEXT NOT NULL CHECK (length(plugin_id) BETWEEN 1 AND 128),
    version TEXT NOT NULL CHECK (length(version) BETWEEN 1 AND 64),
    byte_size BIGINT NOT NULL CHECK (byte_size > 0 AND byte_size <= 134217728),
    storage_path TEXT NOT NULL UNIQUE CHECK (storage_path = user_id::text || '/' || sha256 || '.zip'),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, sha256)
);

-- Per-user plugin-to-package reference table
CREATE TABLE public.sync_user_packages (
    user_id UUID NOT NULL REFERENCES auth.users(id) ON DELETE CASCADE,
    plugin_id TEXT NOT NULL CHECK (length(plugin_id) BETWEEN 1 AND 128),
    sha256 TEXT NOT NULL CHECK (sha256 ~ '^[0-9a-f]{64}$'),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, plugin_id),
    FOREIGN KEY (user_id, sha256) REFERENCES public.sync_plugin_packages(user_id, sha256) ON DELETE CASCADE
);

CREATE INDEX sync_user_packages_user_sha256_idx
    ON public.sync_user_packages (user_id, sha256);

-- Per-user deduplicated clipboard image/file blobs (strictly <= 1 MiB)
CREATE TABLE public.sync_clipboard_blobs (
    user_id UUID NOT NULL REFERENCES auth.users(id) ON DELETE CASCADE,
    sha256 TEXT NOT NULL CHECK (sha256 ~ '^[0-9a-f]{64}$'),
    role TEXT NOT NULL CHECK (role IN ('image', 'file')),
    mime_type TEXT NOT NULL DEFAULT 'application/octet-stream' CHECK (length(mime_type) BETWEEN 1 AND 128),
    byte_size INTEGER NOT NULL CHECK (byte_size > 0 AND byte_size <= 1048576),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, sha256)
);

-- 2. Enable RLS & strict read-only table grants (all mutations go through validated SECURITY DEFINER RPCs)
ALTER TABLE public.sync_cursors ENABLE ROW LEVEL SECURITY;
ALTER TABLE public.sync_devices ENABLE ROW LEVEL SECURITY;
ALTER TABLE public.sync_records ENABLE ROW LEVEL SECURITY;
ALTER TABLE public.sync_plugin_packages ENABLE ROW LEVEL SECURITY;
ALTER TABLE public.sync_user_packages ENABLE ROW LEVEL SECURITY;
ALTER TABLE public.sync_clipboard_blobs ENABLE ROW LEVEL SECURITY;

REVOKE ALL ON TABLE public.sync_cursors FROM PUBLIC, anon, authenticated;
REVOKE ALL ON TABLE public.sync_devices FROM PUBLIC, anon, authenticated;
REVOKE ALL ON TABLE public.sync_records FROM PUBLIC, anon, authenticated;
REVOKE ALL ON TABLE public.sync_plugin_packages FROM PUBLIC, anon, authenticated;
REVOKE ALL ON TABLE public.sync_user_packages FROM PUBLIC, anon, authenticated;
REVOKE ALL ON TABLE public.sync_clipboard_blobs FROM PUBLIC, anon, authenticated;

GRANT SELECT ON TABLE public.sync_cursors TO authenticated;
GRANT SELECT ON TABLE public.sync_devices TO authenticated;
GRANT SELECT ON TABLE public.sync_records TO authenticated;
GRANT SELECT ON TABLE public.sync_plugin_packages TO authenticated;
GRANT SELECT ON TABLE public.sync_user_packages TO authenticated;
GRANT SELECT ON TABLE public.sync_clipboard_blobs TO authenticated;

-- 3. RLS SELECT policies (TO authenticated + initPlan-cached (SELECT auth.uid()))
CREATE POLICY "sync_cursors_select" ON public.sync_cursors
    FOR SELECT TO authenticated
    USING ((SELECT auth.uid()) = user_id);

CREATE POLICY "sync_devices_select" ON public.sync_devices
    FOR SELECT TO authenticated
    USING ((SELECT auth.uid()) = user_id);

CREATE POLICY "sync_records_select" ON public.sync_records
    FOR SELECT TO authenticated
    USING ((SELECT auth.uid()) = user_id);

CREATE POLICY "sync_plugin_packages_select" ON public.sync_plugin_packages
    FOR SELECT TO authenticated
    USING ((SELECT auth.uid()) = user_id);

CREATE POLICY "sync_user_packages_select" ON public.sync_user_packages
    FOR SELECT TO authenticated
    USING ((SELECT auth.uid()) = user_id);

CREATE POLICY "sync_clipboard_blobs_select" ON public.sync_clipboard_blobs
    FOR SELECT TO authenticated
    USING ((SELECT auth.uid()) = user_id);

-- 4. Storage buckets & per-user isolated RLS policies
INSERT INTO storage.buckets (id, name, public, file_size_limit, allowed_mime_types)
VALUES
    ('sol-plugin-packages', 'sol-plugin-packages', false, 134217728, ARRAY['application/zip']),
    ('sol-clipboard-blobs', 'sol-clipboard-blobs', false, 1048576, NULL)
ON CONFLICT (id) DO UPDATE SET
    public = EXCLUDED.public,
    file_size_limit = EXCLUDED.file_size_limit,
    allowed_mime_types = EXCLUDED.allowed_mime_types;

CREATE POLICY "sol_plugin_packages_select"
    ON storage.objects FOR SELECT TO authenticated
    USING (
        bucket_id = 'sol-plugin-packages'
        AND (storage.foldername(name))[1] = ((SELECT auth.uid())::text)
    );

CREATE POLICY "sol_plugin_packages_insert"
    ON storage.objects FOR INSERT TO authenticated
    WITH CHECK (
        bucket_id = 'sol-plugin-packages'
        AND (storage.foldername(name))[1] = ((SELECT auth.uid())::text)
        AND name ~ ('^' || ((SELECT auth.uid())::text) || '/[0-9a-f]{64}\.zip$')
    );

CREATE POLICY "sol_plugin_packages_delete"
    ON storage.objects FOR DELETE TO authenticated
    USING (
        bucket_id = 'sol-plugin-packages'
        AND (storage.foldername(name))[1] = ((SELECT auth.uid())::text)
    );

CREATE POLICY "sol_clipboard_blobs_select"
    ON storage.objects FOR SELECT TO authenticated
    USING (
        bucket_id = 'sol-clipboard-blobs'
        AND (storage.foldername(name))[1] = ((SELECT auth.uid())::text)
    );

CREATE POLICY "sol_clipboard_blobs_insert"
    ON storage.objects FOR INSERT TO authenticated
    WITH CHECK (
        bucket_id = 'sol-clipboard-blobs'
        AND (storage.foldername(name))[1] = ((SELECT auth.uid())::text)
        AND name ~ ('^' || ((SELECT auth.uid())::text) || '/[0-9a-f]{64}$')
    );

CREATE POLICY "sol_clipboard_blobs_delete"
    ON storage.objects FOR DELETE TO authenticated
    USING (
        bucket_id = 'sol-clipboard-blobs'
        AND (storage.foldername(name))[1] = ((SELECT auth.uid())::text)
    );

-- 5. Enable Realtime on sync_cursors for instant cross-device notifications
ALTER TABLE public.sync_cursors REPLICA IDENTITY FULL;
ALTER PUBLICATION supabase_realtime ADD TABLE public.sync_cursors;

-- 6. Internal helper: compute total used bytes for a user (1 GiB quota enforcement)
CREATE FUNCTION public.sync_user_used_bytes(p_uid UUID)
RETURNS BIGINT
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = ''
AS $$
DECLARE
    v_payload_bytes BIGINT := 0;
    v_blob_bytes BIGINT := 0;
    v_package_bytes BIGINT := 0;
BEGIN
    SELECT COALESCE(SUM(r.byte_size) FILTER (WHERE NOT r.deleted), 0)
    INTO v_payload_bytes
    FROM public.sync_records r
    WHERE r.user_id = p_uid;

    SELECT COALESCE(SUM(b.byte_size), 0)
    INTO v_blob_bytes
    FROM public.sync_clipboard_blobs b
    WHERE b.user_id = p_uid;

    SELECT COALESCE(SUM(p.byte_size), 0)
    INTO v_package_bytes
    FROM (
        SELECT DISTINCT up.sha256
        FROM public.sync_user_packages up
        WHERE up.user_id = p_uid
    ) u
    JOIN public.sync_plugin_packages p
      ON p.user_id = p_uid
     AND p.sha256 = u.sha256;

    RETURN v_payload_bytes + v_blob_bytes + v_package_bytes;
END;
$$;

-- 7. RPC Functions
CREATE FUNCTION public.sync_pull(
    p_since BIGINT DEFAULT 0,
    p_device_id TEXT DEFAULT '',
    p_areas TEXT[] DEFAULT ARRAY['preferences', 'installations', 'options', 'entries', 'clipboard']
)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY INVOKER
SET search_path = ''
AS $$
DECLARE
    v_uid UUID := (SELECT auth.uid());
    v_seq BIGINT := 0;
    v_min_seq BIGINT := 0;
    v_since BIGINT := GREATEST(COALESCE(p_since, 0), 0);
    v_device_scope TEXT := CASE
        WHEN NULLIF(p_device_id, '') IS NOT NULL THEN 'device:' || LEFT(p_device_id, 128)
        ELSE NULL
    END;
    v_full_resync BOOLEAN := false;
    v_records JSONB;
BEGIN
    IF v_uid IS NULL THEN
        RAISE EXCEPTION 'not authenticated' USING ERRCODE = '42501';
    END IF;

    IF p_areas IS NOT NULL AND COALESCE(array_length(p_areas, 1), 0) > 16 THEN
        RAISE EXCEPTION 'too many areas' USING ERRCODE = '22023';
    END IF;

    SELECT COALESCE(c.seq, 0), COALESCE(c.min_seq, 0)
    INTO v_seq, v_min_seq
    FROM public.sync_cursors c
    WHERE c.user_id = v_uid;

    v_seq := COALESCE(v_seq, 0);
    v_min_seq := COALESCE(v_min_seq, 0);
    v_full_resync := (v_since > 0 AND v_since < v_min_seq);

    IF v_since = 0 OR v_full_resync THEN
        SELECT COALESCE(
            jsonb_agg(
                jsonb_build_object(
                    'scope', r.scope,
                    'area', r.area,
                    'key', r.record_key,
                    'seq', r.seq,
                    'deleted', r.deleted,
                    'value', r.value,
                    'clientUpdatedAt', r.client_updated_at
                )
                ORDER BY r.seq ASC
            ),
            '[]'::jsonb
        )
        INTO v_records
        FROM public.sync_records r
        WHERE r.user_id = v_uid
          AND NOT r.deleted
          AND (r.scope = 'global' OR (v_device_scope IS NOT NULL AND r.scope = v_device_scope))
          AND (p_areas IS NULL OR r.area = ANY(p_areas));
    ELSE
        SELECT COALESCE(
            jsonb_agg(
                jsonb_build_object(
                    'scope', r.scope,
                    'area', r.area,
                    'key', r.record_key,
                    'seq', r.seq,
                    'deleted', r.deleted,
                    'value', r.value,
                    'clientUpdatedAt', r.client_updated_at
                )
                ORDER BY r.seq ASC
            ),
            '[]'::jsonb
        )
        INTO v_records
        FROM public.sync_records r
        WHERE r.user_id = v_uid
          AND r.seq > v_since
          AND (r.scope = 'global' OR (v_device_scope IS NOT NULL AND r.scope = v_device_scope))
          AND (p_areas IS NULL OR r.area = ANY(p_areas));
    END IF;

    RETURN jsonb_build_object(
        'seq', v_seq,
        'minSeq', v_min_seq,
        'fullResyncRequired', v_full_resync,
        'records', v_records
    );
END;
$$;

CREATE FUNCTION public.sync_push(
    p_device_id TEXT,
    p_device_name TEXT,
    p_platform TEXT,
    p_version TEXT,
    p_changes JSONB
)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = ''
AS $$
DECLARE
    v_uid UUID := (SELECT auth.uid());
    v_quota_bytes CONSTANT BIGINT := 1073741824; -- 1 GiB
    v_device_id TEXT := LEFT(COALESCE(NULLIF(p_device_id, ''), 'unknown'), 128);
    v_own_device_scope TEXT := 'device:' || LEFT(COALESCE(NULLIF(p_device_id, ''), 'unknown'), 128);
    v_now_ms BIGINT := (EXTRACT(EPOCH FROM now()) * 1000)::bigint;
    v_clip_cutoff_ms BIGINT := ((EXTRACT(EPOCH FROM (now() - INTERVAL '30 days'))) * 1000)::bigint;
    v_seq BIGINT;
    v_initial_seq BIGINT;
    v_min_seq BIGINT;
    v_used_before BIGINT;
    v_used_after BIGINT;
    v_change JSONB;
    v_scope TEXT;
    v_area TEXT;
    v_key TEXT;
    v_base_seq_json JSONB;
    v_base_seq BIGINT;
    v_deleted_json JSONB;
    v_deleted BOOLEAN;
    v_value JSONB;
    v_bytes INTEGER;
    v_client_ts_json JSONB;
    v_client_ts BIGINT;
    v_mode TEXT;
    v_existing RECORD;
    v_removed_sha TEXT;
    v_expired RECORD;
    v_gc_max_seq BIGINT;
    v_applied JSONB := '[]'::jsonb;
    v_conflicts JSONB := '[]'::jsonb;
    v_superseded JSONB := '[]'::jsonb;
    v_clipboard_touched BOOLEAN := false;
BEGIN
    IF v_uid IS NULL THEN
        RAISE EXCEPTION 'not authenticated' USING ERRCODE = '42501';
    END IF;

    IF p_changes IS NOT NULL THEN
        IF jsonb_typeof(p_changes) <> 'array' THEN
            RAISE EXCEPTION 'changes must be a JSON array' USING ERRCODE = '22023';
        END IF;
        IF jsonb_array_length(p_changes) > 500 THEN
            RAISE EXCEPTION 'too many changes in a single batch' USING ERRCODE = '22023';
        END IF;
    END IF;

    INSERT INTO public.sync_cursors (user_id, seq, min_seq, updated_at)
    VALUES (v_uid, 0, 0, now())
    ON CONFLICT (user_id) DO NOTHING;

    SELECT c.seq, c.min_seq
    INTO v_seq, v_min_seq
    FROM public.sync_cursors c
    WHERE c.user_id = v_uid
    FOR UPDATE;

    v_initial_seq := v_seq;
    v_used_before := public.sync_user_used_bytes(v_uid);

    INSERT INTO public.sync_devices (user_id, device_id, name, platform, version, last_seen_at)
    VALUES (
        v_uid,
        v_device_id,
        LEFT(COALESCE(NULLIF(p_device_name, ''), 'Sol Desktop'), 256),
        LEFT(COALESCE(NULLIF(p_platform, ''), 'unknown'), 64),
        LEFT(COALESCE(NULLIF(p_version, ''), '0.0.0'), 64),
        now()
    )
    ON CONFLICT (user_id, device_id) DO UPDATE SET
        name = EXCLUDED.name,
        platform = EXCLUDED.platform,
        version = EXCLUDED.version,
        last_seen_at = now();

    IF p_changes IS NOT NULL THEN
        FOR v_change IN SELECT value FROM jsonb_array_elements(p_changes)
        LOOP
            IF jsonb_typeof(v_change) <> 'object' THEN
                RAISE EXCEPTION 'each sync change must be a JSON object' USING ERRCODE = '22023';
            END IF;

            v_scope := COALESCE(NULLIF(v_change->>'scope', ''), 'global');
            v_area := v_change->>'area';
            v_key := v_change->>'key';
            v_mode := COALESCE(NULLIF(v_change->>'mode', ''), 'lww');

            IF v_scope <> 'global' AND v_scope <> v_own_device_scope THEN
                RAISE EXCEPTION 'invalid sync scope: %', v_scope USING ERRCODE = '42501';
            END IF;

            IF v_mode NOT IN ('lww', 'optimistic') THEN
                RAISE EXCEPTION 'invalid sync mode: %', v_mode USING ERRCODE = '22023';
            END IF;

            v_base_seq_json := v_change->'baseSeq';
            IF v_base_seq_json IS NULL OR jsonb_typeof(v_base_seq_json) = 'null' THEN
                v_base_seq := 0;
            ELSIF jsonb_typeof(v_base_seq_json) = 'number'
                  AND (v_change->>'baseSeq') ~ '^[0-9]{1,18}$' THEN
                v_base_seq := (v_change->>'baseSeq')::bigint;
            ELSE
                RAISE EXCEPTION 'invalid baseSeq' USING ERRCODE = '22023';
            END IF;

            v_client_ts_json := v_change->'clientUpdatedAt';
            IF v_client_ts_json IS NULL OR jsonb_typeof(v_client_ts_json) = 'null' THEN
                v_client_ts := v_now_ms;
            ELSIF jsonb_typeof(v_client_ts_json) = 'number'
                  AND (v_change->>'clientUpdatedAt') ~ '^[0-9]{1,18}$' THEN
                v_client_ts := LEAST((v_change->>'clientUpdatedAt')::bigint, v_now_ms + 300000);
            ELSE
                RAISE EXCEPTION 'invalid clientUpdatedAt' USING ERRCODE = '22023';
            END IF;

            v_deleted_json := v_change->'deleted';
            IF v_deleted_json IS NULL OR jsonb_typeof(v_deleted_json) = 'null' THEN
                v_deleted := false;
            ELSIF jsonb_typeof(v_deleted_json) = 'boolean' THEN
                v_deleted := v_deleted_json::boolean;
            ELSE
                RAISE EXCEPTION 'invalid deleted flag' USING ERRCODE = '22023';
            END IF;

            v_value := CASE WHEN v_deleted THEN NULL ELSE v_change->'value' END;
            v_bytes := CASE WHEN v_value IS NULL THEN 0 ELSE octet_length(v_value::text) END;

            IF v_area IS NULL OR v_area NOT IN ('preferences', 'installations', 'options', 'entries', 'clipboard') THEN
                RAISE EXCEPTION 'invalid sync area: %', v_area USING ERRCODE = '22023';
            END IF;

            IF v_key IS NULL OR length(v_key) = 0 OR length(v_key) > 512 THEN
                RAISE EXCEPTION 'invalid sync key' USING ERRCODE = '22023';
            END IF;

            IF v_bytes > 8388608 THEN
                RAISE EXCEPTION 'sync payload exceeds 8 MiB limit' USING ERRCODE = '22023';
            END IF;

            IF v_area = 'clipboard' AND v_bytes > 1048576 THEN
                RAISE EXCEPTION 'clipboard payload exceeds 1 MiB limit' USING ERRCODE = '22023';
            END IF;

            SELECT r.seq, r.deleted, r.value, r.client_updated_at
            INTO v_existing
            FROM public.sync_records r
            WHERE r.user_id = v_uid
              AND r.scope = v_scope
              AND r.area = v_area
              AND r.record_key = v_key;

            IF FOUND AND v_existing.seq > v_base_seq THEN
                IF v_mode = 'optimistic' THEN
                    v_conflicts := v_conflicts || jsonb_build_array(
                        jsonb_build_object(
                            'scope', v_scope,
                            'area', v_area,
                            'key', v_key,
                            'remoteSeq', v_existing.seq,
                            'remoteDeleted', v_existing.deleted,
                            'remoteValue', v_existing.value,
                            'remoteUpdatedAt', v_existing.client_updated_at
                        )
                    );
                    CONTINUE;
                ELSIF v_existing.client_updated_at > v_client_ts THEN
                    v_superseded := v_superseded || jsonb_build_array(
                        jsonb_build_object(
                            'scope', v_scope,
                            'area', v_area,
                            'key', v_key,
                            'remoteSeq', v_existing.seq,
                            'remoteDeleted', v_existing.deleted,
                            'remoteValue', v_existing.value,
                            'remoteUpdatedAt', v_existing.client_updated_at
                        )
                    );
                    CONTINUE;
                END IF;
            END IF;

            v_seq := v_seq + 1;
            INSERT INTO public.sync_records (
                user_id, scope, area, record_key, seq, deleted, value, byte_size, client_updated_at, updated_by_device, updated_at
            )
            VALUES (
                v_uid, v_scope, v_area, v_key, v_seq, v_deleted, v_value, v_bytes, v_client_ts, v_device_id, now()
            )
            ON CONFLICT (user_id, scope, area, record_key) DO UPDATE SET
                seq = EXCLUDED.seq,
                deleted = EXCLUDED.deleted,
                value = EXCLUDED.value,
                byte_size = EXCLUDED.byte_size,
                client_updated_at = EXCLUDED.client_updated_at,
                updated_by_device = EXCLUDED.updated_by_device,
                updated_at = now();

            IF v_area = 'installations' AND v_deleted THEN
                DELETE FROM public.sync_user_packages
                WHERE user_id = v_uid AND plugin_id = v_key
                RETURNING sha256 INTO v_removed_sha;

                IF v_removed_sha IS NOT NULL AND NOT EXISTS (
                    SELECT 1
                    FROM public.sync_user_packages up
                    WHERE up.user_id = v_uid AND up.sha256 = v_removed_sha
                ) THEN
                    DELETE FROM public.sync_plugin_packages
                    WHERE user_id = v_uid AND sha256 = v_removed_sha;
                END IF;
            END IF;

            IF v_area = 'clipboard' THEN
                v_clipboard_touched := true;
            END IF;

            v_applied := v_applied || jsonb_build_array(
                jsonb_build_object(
                    'scope', v_scope,
                    'area', v_area,
                    'key', v_key,
                    'seq', v_seq
                )
            );
        END LOOP;
    END IF;

    -- Unpinned cloud clipboard TTL (30 days) and cap (500 unpinned items); pinned items never expire
    IF v_clipboard_touched THEN
        FOR v_expired IN
            WITH ranked_unpinned AS (
                SELECT
                    r.record_key,
                    CASE
                        WHEN (r.value->>'createdAt') ~ '^[0-9]{1,18}$' THEN (r.value->>'createdAt')::bigint
                        ELSE v_now_ms
                    END AS created_ms,
                    ROW_NUMBER() OVER (
                        ORDER BY
                            CASE
                                WHEN (r.value->>'createdAt') ~ '^[0-9]{1,18}$' THEN (r.value->>'createdAt')::bigint
                                ELSE 0
                            END DESC,
                            r.seq DESC
                    ) AS rn
                FROM public.sync_records r
                WHERE r.user_id = v_uid
                  AND r.scope = 'global'
                  AND r.area = 'clipboard'
                  AND NOT r.deleted
                  AND COALESCE((r.value->>'pinned')::boolean, false) = false
            )
            SELECT record_key
            FROM ranked_unpinned
            WHERE created_ms < v_clip_cutoff_ms OR rn > 500
        LOOP
            v_seq := v_seq + 1;
            UPDATE public.sync_records
            SET seq = v_seq,
                deleted = true,
                value = NULL,
                byte_size = 0,
                client_updated_at = v_now_ms,
                updated_at = now()
            WHERE user_id = v_uid
              AND scope = 'global'
              AND area = 'clipboard'
              AND record_key = v_expired.record_key;
        END LOOP;
    END IF;

    -- Tombstone GC: physically remove tombstones older than 90 days and advance min_seq
    WITH gc_deleted AS (
        DELETE FROM public.sync_records
        WHERE user_id = v_uid
          AND deleted = true
          AND updated_at < (now() - INTERVAL '90 days')
        RETURNING seq
    )
    SELECT MAX(seq) INTO v_gc_max_seq FROM gc_deleted;

    IF v_gc_max_seq IS NOT NULL AND v_gc_max_seq > v_min_seq THEN
        v_min_seq := v_gc_max_seq;
    END IF;

    IF v_seq > v_initial_seq THEN
        v_used_after := public.sync_user_used_bytes(v_uid);
        IF v_used_after > v_quota_bytes AND v_used_after > v_used_before THEN
            RAISE EXCEPTION 'storage quota exceeded' USING ERRCODE = '53100';
        END IF;
    END IF;

    IF v_seq > v_initial_seq OR v_gc_max_seq IS NOT NULL THEN
        UPDATE public.sync_cursors
        SET seq = v_seq,
            min_seq = v_min_seq,
            updated_at = now()
        WHERE user_id = v_uid;
    END IF;

    RETURN jsonb_build_object(
        'seq', v_seq,
        'applied', v_applied,
        'conflicts', v_conflicts,
        'superseded', v_superseded
    );
END;
$$;

CREATE FUNCTION public.sync_overview(
    p_device_id TEXT,
    p_device_name TEXT,
    p_platform TEXT,
    p_version TEXT
)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = ''
AS $$
DECLARE
    v_uid UUID := (SELECT auth.uid());
    v_own_device_scope TEXT := CASE
        WHEN NULLIF(p_device_id, '') IS NOT NULL THEN 'device:' || LEFT(p_device_id, 128)
        ELSE NULL
    END;
    v_devices JSONB;
    v_payload_bytes BIGINT;
    v_image_bytes BIGINT;
    v_file_bytes BIGINT;
    v_package_bytes BIGINT;
    v_record_count BIGINT;
    v_clipboard_items BIGINT;
    v_device_record_count BIGINT;
BEGIN
    IF v_uid IS NULL THEN
        RAISE EXCEPTION 'not authenticated' USING ERRCODE = '42501';
    END IF;

    IF p_device_id IS NOT NULL AND length(p_device_id) > 0 THEN
        INSERT INTO public.sync_devices (user_id, device_id, name, platform, version, last_seen_at)
        VALUES (
            v_uid,
            LEFT(p_device_id, 128),
            LEFT(COALESCE(NULLIF(p_device_name, ''), 'Sol Desktop'), 256),
            LEFT(COALESCE(NULLIF(p_platform, ''), 'unknown'), 64),
            LEFT(COALESCE(NULLIF(p_version, ''), '0.0.0'), 64),
            now()
        )
        ON CONFLICT (user_id, device_id) DO UPDATE SET
            name = EXCLUDED.name,
            platform = EXCLUDED.platform,
            version = EXCLUDED.version,
            last_seen_at = now();
    END IF;

    SELECT COALESCE(
        jsonb_agg(
            jsonb_build_object(
                'id', d.device_id,
                'name', d.name,
                'platform', d.platform,
                'version', d.version,
                'lastSeenAt', (EXTRACT(EPOCH FROM d.last_seen_at) * 1000)::bigint
            )
            ORDER BY d.last_seen_at DESC
        ),
        '[]'::jsonb
    )
    INTO v_devices
    FROM public.sync_devices d
    WHERE d.user_id = v_uid;

    SELECT
        COALESCE(SUM(r.byte_size) FILTER (WHERE NOT r.deleted), 0),
        COALESCE(COUNT(*) FILTER (WHERE NOT r.deleted), 0),
        COALESCE(COUNT(*) FILTER (WHERE r.area = 'clipboard' AND NOT r.deleted), 0),
        COALESCE(COUNT(*) FILTER (WHERE NOT r.deleted AND v_own_device_scope IS NOT NULL AND r.scope = v_own_device_scope), 0)
    INTO v_payload_bytes, v_record_count, v_clipboard_items, v_device_record_count
    FROM public.sync_records r
    WHERE r.user_id = v_uid;

    SELECT
        COALESCE(SUM(b.byte_size) FILTER (WHERE b.role = 'image'), 0),
        COALESCE(SUM(b.byte_size) FILTER (WHERE b.role = 'file'), 0)
    INTO v_image_bytes, v_file_bytes
    FROM public.sync_clipboard_blobs b
    WHERE b.user_id = v_uid;

    SELECT COALESCE(SUM(p.byte_size), 0)
    INTO v_package_bytes
    FROM (
        SELECT DISTINCT up.sha256
        FROM public.sync_user_packages up
        WHERE up.user_id = v_uid
    ) u
    JOIN public.sync_plugin_packages p
      ON p.user_id = v_uid
     AND p.sha256 = u.sha256;

    RETURN jsonb_build_object(
        'devices', v_devices,
        'usage', jsonb_build_object(
            'payloadBytes', v_payload_bytes,
            'imageBytes', v_image_bytes,
            'fileBytes', v_file_bytes,
            'attachmentQuota', 1073741824,
            'packageBytes', v_package_bytes,
            'recordCount', v_record_count,
            'clipboardItems', v_clipboard_items,
            'deviceRecordCount', v_device_record_count,
            'imageLimit', 1048576,
            'packageLimit', 134217728
        )
    );
END;
$$;

-- Copy/adopt device-scoped records from a previous or other device to the current device
CREATE FUNCTION public.sync_adopt_device(
    p_source_device_id TEXT,
    p_target_device_id TEXT,
    p_remove_source BOOLEAN DEFAULT false
)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = ''
AS $$
DECLARE
    v_uid UUID := (SELECT auth.uid());
    v_source_id TEXT := LEFT(COALESCE(NULLIF(p_source_device_id, ''), ''), 128);
    v_target_id TEXT := LEFT(COALESCE(NULLIF(p_target_device_id, ''), ''), 128);
    v_source_scope TEXT;
    v_target_scope TEXT;
    v_seq BIGINT := 0;
    v_now_ms BIGINT := (EXTRACT(EPOCH FROM now()) * 1000)::bigint;
    v_rec RECORD;
    v_copied INTEGER := 0;
BEGIN
    IF v_uid IS NULL THEN
        RAISE EXCEPTION 'not authenticated' USING ERRCODE = '42501';
    END IF;

    IF v_source_id = '' OR v_target_id = '' OR v_source_id = v_target_id THEN
        RAISE EXCEPTION 'invalid source or target device' USING ERRCODE = '22023';
    END IF;

    v_source_scope := 'device:' || v_source_id;
    v_target_scope := 'device:' || v_target_id;

    INSERT INTO public.sync_cursors (user_id, seq, min_seq, updated_at)
    VALUES (v_uid, 0, 0, now())
    ON CONFLICT (user_id) DO NOTHING;

    SELECT c.seq
    INTO v_seq
    FROM public.sync_cursors c
    WHERE c.user_id = v_uid
    FOR UPDATE;

    FOR v_rec IN
        SELECT r.area, r.record_key, r.value, r.byte_size
        FROM public.sync_records r
        WHERE r.user_id = v_uid
          AND r.scope = v_source_scope
          AND NOT r.deleted
    LOOP
        v_seq := v_seq + 1;
        INSERT INTO public.sync_records (
            user_id, scope, area, record_key, seq, deleted, value, byte_size, client_updated_at, updated_by_device, updated_at
        )
        VALUES (
            v_uid, v_target_scope, v_rec.area, v_rec.record_key, v_seq, false, v_rec.value, v_rec.byte_size, v_now_ms, v_target_id, now()
        )
        ON CONFLICT (user_id, scope, area, record_key) DO UPDATE SET
            seq = EXCLUDED.seq,
            deleted = false,
            value = EXCLUDED.value,
            byte_size = EXCLUDED.byte_size,
            client_updated_at = EXCLUDED.client_updated_at,
            updated_by_device = EXCLUDED.updated_by_device,
            updated_at = now();
        v_copied := v_copied + 1;
    END LOOP;

    IF COALESCE(p_remove_source, false) THEN
        DELETE FROM public.sync_records
        WHERE user_id = v_uid AND scope = v_source_scope;

        DELETE FROM public.sync_devices
        WHERE user_id = v_uid AND device_id = v_source_id;
    END IF;

    IF v_copied > 0 THEN
        UPDATE public.sync_cursors
        SET seq = v_seq, updated_at = now()
        WHERE user_id = v_uid;
    END IF;

    RETURN jsonb_build_object(
        'ok', true,
        'seq', v_seq,
        'copiedCount', v_copied
    );
END;
$$;

-- Remove an offline/old device and purge its device-scoped cloud records
CREATE FUNCTION public.sync_remove_device(p_device_id TEXT)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = ''
AS $$
DECLARE
    v_uid UUID := (SELECT auth.uid());
    v_device_id TEXT := LEFT(COALESCE(NULLIF(p_device_id, ''), ''), 128);
BEGIN
    IF v_uid IS NULL THEN
        RAISE EXCEPTION 'not authenticated' USING ERRCODE = '42501';
    END IF;

    IF v_device_id = '' THEN
        RAISE EXCEPTION 'invalid device_id' USING ERRCODE = '22023';
    END IF;

    DELETE FROM public.sync_records
    WHERE user_id = v_uid AND scope = 'device:' || v_device_id;

    DELETE FROM public.sync_devices
    WHERE user_id = v_uid AND device_id = v_device_id;

    RETURN jsonb_build_object('ok', true);
END;
$$;

-- Check which plugin package SHA-256 hashes are NOT yet stored for the current user
CREATE FUNCTION public.sync_check_packages(p_hashes TEXT[])
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = ''
AS $$
DECLARE
    v_uid UUID := (SELECT auth.uid());
    v_missing JSONB;
BEGIN
    IF v_uid IS NULL THEN
        RAISE EXCEPTION 'not authenticated' USING ERRCODE = '42501';
    END IF;

    IF COALESCE(array_length(p_hashes, 1), 0) > 500 THEN
        RAISE EXCEPTION 'too many hashes' USING ERRCODE = '22023';
    END IF;

    SELECT COALESCE(jsonb_agg(h), '[]'::jsonb)
    INTO v_missing
    FROM (
        SELECT DISTINCT h
        FROM unnest(COALESCE(p_hashes, ARRAY[]::text[])) AS h
        WHERE h ~ '^[0-9a-f]{64}$'
          AND NOT EXISTS (
              SELECT 1
              FROM public.sync_plugin_packages p
              JOIN storage.objects o
                ON o.bucket_id = 'sol-plugin-packages'
               AND o.name = p.storage_path
              WHERE p.user_id = v_uid
                AND p.sha256 = h
          )
    ) t;

    RETURN jsonb_build_object('missing', v_missing);
END;
$$;

-- Register a per-user content-addressed plugin package (with server-side 1 GiB quota check)
CREATE FUNCTION public.sync_register_package(
    p_sha256 TEXT,
    p_plugin_id TEXT,
    p_version TEXT,
    p_byte_size BIGINT
)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = ''
AS $$
DECLARE
    v_uid UUID := (SELECT auth.uid());
    v_quota_bytes CONSTANT BIGINT := 1073741824; -- 1 GiB
    v_path TEXT;
    v_obj_size BIGINT;
    v_rows INTEGER := 0;
    v_used_after BIGINT;
BEGIN
    IF v_uid IS NULL THEN
        RAISE EXCEPTION 'not authenticated' USING ERRCODE = '42501';
    END IF;

    IF p_sha256 IS NULL OR p_sha256 !~ '^[0-9a-f]{64}$' THEN
        RAISE EXCEPTION 'invalid package sha256' USING ERRCODE = '22023';
    END IF;

    IF p_plugin_id IS NULL OR length(p_plugin_id) = 0 OR length(p_plugin_id) > 128 THEN
        RAISE EXCEPTION 'invalid plugin_id' USING ERRCODE = '22023';
    END IF;

    IF p_version IS NULL OR length(p_version) = 0 OR length(p_version) > 64 THEN
        RAISE EXCEPTION 'invalid version' USING ERRCODE = '22023';
    END IF;

    INSERT INTO public.sync_cursors (user_id, seq, min_seq, updated_at)
    VALUES (v_uid, 0, 0, now())
    ON CONFLICT (user_id) DO NOTHING;

    PERFORM 1
    FROM public.sync_cursors c
    WHERE c.user_id = v_uid
    FOR UPDATE;

    v_path := v_uid::text || '/' || p_sha256 || '.zip';

    SELECT CASE
        WHEN (o.metadata->>'size') ~ '^[0-9]{1,18}$' THEN (o.metadata->>'size')::bigint
        ELSE p_byte_size
    END
    INTO v_obj_size
    FROM storage.objects o
    WHERE o.bucket_id = 'sol-plugin-packages'
      AND o.name = v_path;

    IF NOT FOUND THEN
        RAISE EXCEPTION 'package archive not found in storage' USING ERRCODE = 'P0002';
    END IF;

    IF v_obj_size IS NULL OR v_obj_size <= 0 OR v_obj_size > 134217728 THEN
        RAISE EXCEPTION 'invalid package size' USING ERRCODE = '22023';
    END IF;

    INSERT INTO public.sync_plugin_packages (user_id, sha256, plugin_id, version, byte_size, storage_path)
    VALUES (v_uid, p_sha256, p_plugin_id, p_version, v_obj_size, v_path)
    ON CONFLICT (user_id, sha256) DO NOTHING;

    GET DIAGNOSTICS v_rows = ROW_COUNT;

    INSERT INTO public.sync_user_packages (user_id, plugin_id, sha256, updated_at)
    VALUES (v_uid, p_plugin_id, p_sha256, now())
    ON CONFLICT (user_id, plugin_id) DO UPDATE SET
        sha256 = EXCLUDED.sha256,
        updated_at = now();

    v_used_after := public.sync_user_used_bytes(v_uid);
    IF v_used_after > v_quota_bytes THEN
        RAISE EXCEPTION 'storage quota exceeded' USING ERRCODE = '53100';
    END IF;

    RETURN jsonb_build_object(
        'ok', true,
        'deduplicated', (v_rows = 0),
        'byteSize', v_obj_size
    );
END;
$$;

-- Check which clipboard blobs (<= 1 MiB) are missing for the current user
CREATE FUNCTION public.sync_check_clipboard_blobs(p_hashes TEXT[])
RETURNS JSONB
LANGUAGE plpgsql
SECURITY INVOKER
SET search_path = ''
AS $$
DECLARE
    v_uid UUID := (SELECT auth.uid());
    v_missing JSONB;
BEGIN
    IF v_uid IS NULL THEN
        RAISE EXCEPTION 'not authenticated' USING ERRCODE = '42501';
    END IF;

    IF COALESCE(array_length(p_hashes, 1), 0) > 500 THEN
        RAISE EXCEPTION 'too many hashes' USING ERRCODE = '22023';
    END IF;

    SELECT COALESCE(jsonb_agg(h), '[]'::jsonb)
    INTO v_missing
    FROM (
        SELECT DISTINCT h
        FROM unnest(COALESCE(p_hashes, ARRAY[]::text[])) AS h
        WHERE h ~ '^[0-9a-f]{64}$'
          AND NOT EXISTS (
              SELECT 1
              FROM public.sync_clipboard_blobs b
              WHERE b.user_id = v_uid
                AND b.sha256 = h
          )
    ) t;

    RETURN jsonb_build_object('missing', v_missing);
END;
$$;

-- Register a per-user clipboard blob (validating storage object + 1 GiB quota)
CREATE FUNCTION public.sync_register_clipboard_blob(
    p_sha256 TEXT,
    p_role TEXT,
    p_mime_type TEXT,
    p_byte_size INTEGER
)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = ''
AS $$
DECLARE
    v_uid UUID := (SELECT auth.uid());
    v_quota_bytes CONSTANT BIGINT := 1073741824; -- 1 GiB
    v_path TEXT;
    v_obj_size BIGINT;
    v_mime TEXT;
    v_used_after BIGINT;
BEGIN
    IF v_uid IS NULL THEN
        RAISE EXCEPTION 'not authenticated' USING ERRCODE = '42501';
    END IF;

    IF p_sha256 IS NULL OR p_sha256 !~ '^[0-9a-f]{64}$' THEN
        RAISE EXCEPTION 'invalid blob sha256' USING ERRCODE = '22023';
    END IF;

    IF p_role IS NULL OR p_role NOT IN ('image', 'file') THEN
        RAISE EXCEPTION 'invalid blob role' USING ERRCODE = '22023';
    END IF;

    v_mime := LEFT(COALESCE(NULLIF(p_mime_type, ''), 'application/octet-stream'), 128);

    INSERT INTO public.sync_cursors (user_id, seq, min_seq, updated_at)
    VALUES (v_uid, 0, 0, now())
    ON CONFLICT (user_id) DO NOTHING;

    PERFORM 1
    FROM public.sync_cursors c
    WHERE c.user_id = v_uid
    FOR UPDATE;

    v_path := v_uid::text || '/' || p_sha256;

    SELECT CASE
        WHEN (o.metadata->>'size') ~ '^[0-9]{1,18}$' THEN (o.metadata->>'size')::bigint
        ELSE p_byte_size::bigint
    END
    INTO v_obj_size
    FROM storage.objects o
    WHERE o.bucket_id = 'sol-clipboard-blobs'
      AND o.name = v_path;

    IF NOT FOUND THEN
        RAISE EXCEPTION 'clipboard blob not found in storage' USING ERRCODE = 'P0002';
    END IF;

    IF v_obj_size IS NULL OR v_obj_size <= 0 OR v_obj_size > 1048576 THEN
        RAISE EXCEPTION 'invalid clipboard blob size' USING ERRCODE = '22023';
    END IF;

    INSERT INTO public.sync_clipboard_blobs (user_id, sha256, role, mime_type, byte_size, created_at)
    VALUES (v_uid, p_sha256, p_role, v_mime, v_obj_size::integer, now())
    ON CONFLICT (user_id, sha256) DO UPDATE SET
        role = EXCLUDED.role,
        mime_type = EXCLUDED.mime_type,
        byte_size = EXCLUDED.byte_size;

    v_used_after := public.sync_user_used_bytes(v_uid);
    IF v_used_after > v_quota_bytes THEN
        RAISE EXCEPTION 'storage quota exceeded' USING ERRCODE = '53100';
    END IF;

    RETURN jsonb_build_object(
        'ok', true,
        'byteSize', v_obj_size
    );
END;
$$;

-- Quota-full automatic eviction (1 GiB): reclaim orphan blobs first, then oldest unpinned
-- clipboard cloud copies as tombstones (bumping seq so other devices receive deletions).
CREATE FUNCTION public.sync_evict_clipboard_for_quota(
    p_needed_bytes BIGINT,
    p_keep_keys TEXT[] DEFAULT ARRAY[]::text[]
)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = ''
AS $$
DECLARE
    v_uid UUID := (SELECT auth.uid());
    v_quota_bytes CONSTANT BIGINT := 1073741824; -- 1 GiB
    v_needed BIGINT := GREATEST(COALESCE(p_needed_bytes, 0), 0);
    v_seq BIGINT := 0;
    v_current_used BIGINT := 0;
    v_deficit BIGINT := 0;
    v_freed BIGINT := 0;
    v_blob_sizes JSONB := '{}'::jsonb;
    v_blob_refs JSONB := '{}'::jsonb;
    v_evict_keys TEXT[] := ARRAY[]::text[];
    v_evict_blobs TEXT[] := ARRAY[]::text[];
    v_blob RECORD;
    v_rec RECORD;
    v_sha TEXT;
    v_evict_key TEXT;
    v_next_cnt INTEGER;
BEGIN
    IF v_uid IS NULL THEN
        RAISE EXCEPTION 'not authenticated' USING ERRCODE = '42501';
    END IF;

    IF COALESCE(array_length(p_keep_keys, 1), 0) > 2000 THEN
        RAISE EXCEPTION 'too many keep keys' USING ERRCODE = '22023';
    END IF;

    INSERT INTO public.sync_cursors (user_id, seq, min_seq, updated_at)
    VALUES (v_uid, 0, 0, now())
    ON CONFLICT (user_id) DO NOTHING;

    SELECT c.seq
    INTO v_seq
    FROM public.sync_cursors c
    WHERE c.user_id = v_uid
    FOR UPDATE;

    v_current_used := public.sync_user_used_bytes(v_uid);
    v_deficit := (v_current_used + v_needed) - v_quota_bytes;

    IF v_deficit <= 0 THEN
        RETURN jsonb_build_object(
            'ok', true,
            'evictedKeys', '[]'::jsonb,
            'evictedBlobs', '[]'::jsonb,
            'freedBytes', 0
        );
    END IF;

    IF v_needed > v_quota_bytes THEN
        RETURN jsonb_build_object(
            'ok', false,
            'evictedKeys', '[]'::jsonb,
            'evictedBlobs', '[]'::jsonb,
            'freedBytes', 0
        );
    END IF;

    SELECT COALESCE(jsonb_object_agg(b.sha256, b.byte_size), '{}'::jsonb)
    INTO v_blob_sizes
    FROM public.sync_clipboard_blobs b
    WHERE b.user_id = v_uid;

    WITH active_refs AS (
        SELECT DISTINCT r.record_key, s.sha
        FROM public.sync_records r
        CROSS JOIN LATERAL (
            SELECT r.value->'imageBlob'->>'sha256' AS sha
            WHERE r.value ? 'imageBlob' AND jsonb_typeof(r.value->'imageBlob') = 'object'
            UNION ALL
            SELECT elem->>'sha256' AS sha
            FROM jsonb_array_elements(
                CASE
                    WHEN jsonb_typeof(r.value->'fileBlobs') = 'array' THEN r.value->'fileBlobs'
                    ELSE '[]'::jsonb
                END
            ) AS elem
        ) s
        WHERE r.user_id = v_uid
          AND r.scope = 'global'
          AND r.area = 'clipboard'
          AND NOT r.deleted
          AND s.sha IS NOT NULL
          AND length(s.sha) = 64
    ),
    ref_counts AS (
        SELECT sha, count(*)::integer AS cnt
        FROM active_refs
        GROUP BY sha
    )
    SELECT COALESCE(jsonb_object_agg(sha, cnt), '{}'::jsonb)
    INTO v_blob_refs
    FROM ref_counts;

    FOR v_blob IN
        SELECT b.sha256, b.byte_size
        FROM public.sync_clipboard_blobs b
        WHERE b.user_id = v_uid
          AND NOT (v_blob_refs ? b.sha256)
        ORDER BY b.created_at ASC, b.sha256 ASC
    LOOP
        v_evict_blobs := array_append(v_evict_blobs, v_blob.sha256);
        v_freed := v_freed + v_blob.byte_size;
    END LOOP;

    FOR v_rec IN
        SELECT r.record_key, r.byte_size, r.value
        FROM public.sync_records r
        WHERE r.user_id = v_uid
          AND r.scope = 'global'
          AND r.area = 'clipboard'
          AND NOT r.deleted
          AND (
              CASE
                  WHEN jsonb_typeof(r.value->'pinned') = 'boolean' THEN (r.value->'pinned')::boolean
                  ELSE false
              END
          ) = false
          AND NOT (r.record_key = ANY(COALESCE(p_keep_keys, ARRAY[]::text[])))
        ORDER BY
            CASE
                WHEN (r.value->>'createdAt') ~ '^-?[0-9]{1,18}$' THEN (r.value->>'createdAt')::bigint
                ELSE 0
            END ASC,
            r.seq ASC
    LOOP
        EXIT WHEN v_freed >= v_deficit;

        v_evict_keys := array_append(v_evict_keys, v_rec.record_key);
        v_freed := v_freed + v_rec.byte_size;

        FOR v_sha IN
            SELECT DISTINCT s.sha
            FROM (
                SELECT v_rec.value->'imageBlob'->>'sha256' AS sha
                WHERE v_rec.value ? 'imageBlob' AND jsonb_typeof(v_rec.value->'imageBlob') = 'object'
                UNION ALL
                SELECT elem->>'sha256' AS sha
                FROM jsonb_array_elements(
                    CASE
                        WHEN jsonb_typeof(v_rec.value->'fileBlobs') = 'array' THEN v_rec.value->'fileBlobs'
                        ELSE '[]'::jsonb
                    END
                ) AS elem
            ) s
            WHERE s.sha IS NOT NULL AND length(s.sha) = 64
        LOOP
            IF v_blob_refs ? v_sha THEN
                v_next_cnt := ((v_blob_refs->>v_sha)::integer) - 1;
                IF v_next_cnt <= 0 THEN
                    v_blob_refs := v_blob_refs - v_sha;
                    IF v_blob_sizes ? v_sha THEN
                        v_evict_blobs := array_append(v_evict_blobs, v_sha);
                        v_freed := v_freed + ((v_blob_sizes->>v_sha)::bigint);
                    END IF;
                ELSE
                    v_blob_refs := jsonb_set(v_blob_refs, ARRAY[v_sha], to_jsonb(v_next_cnt));
                END IF;
            END IF;
        END LOOP;
    END LOOP;

    IF v_freed < v_deficit THEN
        RETURN jsonb_build_object(
            'ok', false,
            'evictedKeys', '[]'::jsonb,
            'evictedBlobs', '[]'::jsonb,
            'freedBytes', 0
        );
    END IF;

    IF array_length(v_evict_keys, 1) IS NOT NULL THEN
        FOR v_evict_key IN SELECT unnest(v_evict_keys)
        LOOP
            v_seq := v_seq + 1;
            UPDATE public.sync_records
            SET seq = v_seq,
                deleted = true,
                value = NULL,
                byte_size = 0,
                updated_at = now()
            WHERE user_id = v_uid
              AND scope = 'global'
              AND area = 'clipboard'
              AND record_key = v_evict_key;
        END LOOP;

        UPDATE public.sync_cursors
        SET seq = v_seq,
            updated_at = now()
        WHERE user_id = v_uid;
    END IF;

    IF array_length(v_evict_blobs, 1) IS NOT NULL THEN
        DELETE FROM public.sync_clipboard_blobs
        WHERE user_id = v_uid
          AND sha256 = ANY(v_evict_blobs);
    END IF;

    RETURN jsonb_build_object(
        'ok', true,
        'evictedKeys', COALESCE(to_jsonb(v_evict_keys), '[]'::jsonb),
        'evictedBlobs', COALESCE(to_jsonb(v_evict_blobs), '[]'::jsonb),
        'freedBytes', v_freed
    );
END;
$$;

-- 8. Restrict execute permissions
REVOKE ALL ON FUNCTION public.sync_user_used_bytes(UUID) FROM PUBLIC, anon, authenticated;
REVOKE ALL ON FUNCTION public.sync_pull(BIGINT, TEXT, TEXT[]) FROM PUBLIC, anon;
REVOKE ALL ON FUNCTION public.sync_push(TEXT, TEXT, TEXT, TEXT, JSONB) FROM PUBLIC, anon;
REVOKE ALL ON FUNCTION public.sync_overview(TEXT, TEXT, TEXT, TEXT) FROM PUBLIC, anon;
REVOKE ALL ON FUNCTION public.sync_adopt_device(TEXT, TEXT, BOOLEAN) FROM PUBLIC, anon;
REVOKE ALL ON FUNCTION public.sync_remove_device(TEXT) FROM PUBLIC, anon;
REVOKE ALL ON FUNCTION public.sync_check_packages(TEXT[]) FROM PUBLIC, anon;
REVOKE ALL ON FUNCTION public.sync_register_package(TEXT, TEXT, TEXT, BIGINT) FROM PUBLIC, anon;
REVOKE ALL ON FUNCTION public.sync_check_clipboard_blobs(TEXT[]) FROM PUBLIC, anon;
REVOKE ALL ON FUNCTION public.sync_register_clipboard_blob(TEXT, TEXT, TEXT, INTEGER) FROM PUBLIC, anon;
REVOKE ALL ON FUNCTION public.sync_evict_clipboard_for_quota(BIGINT, TEXT[]) FROM PUBLIC, anon;

GRANT EXECUTE ON FUNCTION public.sync_pull(BIGINT, TEXT, TEXT[]) TO authenticated;
GRANT EXECUTE ON FUNCTION public.sync_push(TEXT, TEXT, TEXT, TEXT, JSONB) TO authenticated;
GRANT EXECUTE ON FUNCTION public.sync_overview(TEXT, TEXT, TEXT, TEXT) TO authenticated;
GRANT EXECUTE ON FUNCTION public.sync_adopt_device(TEXT, TEXT, BOOLEAN) TO authenticated;
GRANT EXECUTE ON FUNCTION public.sync_remove_device(TEXT) TO authenticated;
GRANT EXECUTE ON FUNCTION public.sync_check_packages(TEXT[]) TO authenticated;
GRANT EXECUTE ON FUNCTION public.sync_register_package(TEXT, TEXT, TEXT, BIGINT) TO authenticated;
GRANT EXECUTE ON FUNCTION public.sync_check_clipboard_blobs(TEXT[]) TO authenticated;
GRANT EXECUTE ON FUNCTION public.sync_register_clipboard_blob(TEXT, TEXT, TEXT, INTEGER) TO authenticated;
GRANT EXECUTE ON FUNCTION public.sync_evict_clipboard_for_quota(BIGINT, TEXT[]) TO authenticated;
