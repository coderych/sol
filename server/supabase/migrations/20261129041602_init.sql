-- Sol account sync. Install once in a Supabase project with Auth and Storage enabled.
create schema sync;
revoke all on schema sync from public, anon, authenticated, service_role;

create domain sync.plugin_id as text check (value ~ '^[a-z0-9][a-z0-9._-]{0,127}$');
create domain sync.plugin_version as text check (value ~ '^[0-9][0-9A-Za-z.+-]{0,127}$');
create domain sync.sha256 as text check (value ~ '^[0-9a-f]{64}$');
create domain sync.clipboard_id as text
  check (value ~ '^clipboard-[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$');

create table sync.users (
  id uuid primary key references auth.users (id) on delete cascade,
  display_name text check (char_length(display_name) between 1 and 80),
  revision bigint not null check (revision > 0),
  deleted_at timestamptz,
  check ((deleted_at is null) = (display_name is not null))
);

create table sync.user_settings (
  user_id uuid references auth.users (id) on delete cascade,
  key text check (key in (
    'theme', 'language', 'blur_policy', 'blur_delay_ms', 'auto_paste_seconds',
    'clear_query_after_launch', 'space_to_open', 'clear_search_idle', 'return_to_search',
    'return_to_search_after_execute', 'plugin_escape_behavior', 'plugin_session_idle_minutes',
    'show_hotkey_hint', 'show_result_path', 'show_host_commands', 'show_recent', 'display_mode',
    'max_results', 'animations_enabled', 'placeholder'
  )),
  value jsonb,
  revision bigint not null check (revision > 0),
  deleted_at timestamptz,
  primary key (user_id, key),
  check (case
    when deleted_at is not null then value is null
    when value is null then false
    when key in ('blur_delay_ms','auto_paste_seconds','plugin_session_idle_minutes','max_results') then
      jsonb_typeof(value) = 'number' and (value #>> '{}')::numeric between -2147483648 and 2147483647
      and (value #>> '{}')::numeric = trunc((value #>> '{}')::numeric)
    when key in ('clear_query_after_launch','space_to_open','return_to_search_after_execute','show_hotkey_hint',
      'show_result_path','show_host_commands','show_recent','animations_enabled') then jsonb_typeof(value) = 'boolean'
    else jsonb_typeof(value) = 'string' and char_length(value #>> '{}') <= 512 end)
);

create table sync.plugin_packages (
  id uuid primary key default gen_random_uuid(),
  plugin_id sync.plugin_id not null,
  version sync.plugin_version not null,
  sha256 sync.sha256 not null unique,
  size_bytes integer not null check (size_bytes between 1 and 134217728),
  unique (id, plugin_id, version)
);

create table sync.user_plugins (
  user_id uuid references auth.users (id) on delete cascade,
  plugin_id sync.plugin_id,
  version sync.plugin_version,
  enabled boolean,
  package_id uuid,
  revision bigint not null check (revision > 0),
  deleted_at timestamptz,
  primary key (user_id, plugin_id),
  foreign key (package_id, plugin_id, version) references sync.plugin_packages (id, plugin_id, version),
  check (num_nonnulls(version, enabled, package_id) = case when deleted_at is null then 3 else 0 end)
);

create table sync.user_plugin_settings (
  user_id uuid references auth.users (id) on delete cascade,
  plugin_id sync.plugin_id,
  schema_hash sync.sha256,
  config jsonb check (jsonb_typeof(config) = 'object' and octet_length(config::text) <= 1200000),
  revision bigint not null check (revision > 0),
  deleted_at timestamptz,
  primary key (user_id, plugin_id),
  check (num_nonnulls(schema_hash, config) = case when deleted_at is null then 2 else 0 end)
);

create table sync.user_plugin_data (
  user_id uuid references auth.users (id) on delete cascade,
  plugin_id sync.plugin_id,
  key text check (octet_length(key) <= 128),
  value jsonb check (octet_length(value::text) <= 80000),
  revision bigint not null check (revision > 0),
  deleted_at timestamptz,
  primary key (user_id, plugin_id, key),
  check ((deleted_at is null) = (value is not null))
);

create table sync.clipboard_history (
  user_id uuid references auth.users (id) on delete cascade,
  id sync.clipboard_id,
  copied_at timestamptz(3) check (copied_at between timestamptz '1970-01-01 00:00:00Z' and timestamptz '9999-12-31 23:59:59.999Z'),
  pinned boolean,
  text text check (octet_length(text) between 1 and 262144),
  image_hash sync.sha256,
  image_mime text check (image_mime in ('image/png','image/jpeg','image/gif','image/webp','image/bmp','image/tiff','image/x-icon')),
  image_size_bytes integer check (image_size_bytes between 1 and 10485760),
  image_width integer check (image_width between 1 and 8192),
  image_height integer check (image_height between 1 and 8192),
  revision bigint not null check (revision > 0),
  deleted_at timestamptz,
  primary key (user_id, id),
  check (image_width::bigint * image_height <= 20000000),
  check (num_nonnulls(image_mime, image_size_bytes, image_width, image_height) = case when image_hash is null then 0 else 4 end),
  check (case when deleted_at is null then copied_at is not null and pinned is not null and num_nonnulls(text, image_hash) > 0
    else num_nonnulls(copied_at, pinned, text, image_hash) = 0 end)
);

create table sync.user_revisions (
  user_id uuid primary key references auth.users (id) on delete cascade,
  last_revision bigint not null default 0 check (last_revision >= 0)
);

create index on sync.user_settings (user_id, revision);
create index on sync.user_plugins (user_id, revision);
create index on sync.user_plugin_settings (user_id, revision);
create index on sync.user_plugin_data (user_id, revision);
create index on sync.clipboard_history (user_id, revision);
create index on sync.user_plugins (package_id) where package_id is not null;

alter table sync.users enable row level security;
alter table sync.user_settings enable row level security;
alter table sync.plugin_packages enable row level security;
alter table sync.user_plugins enable row level security;
alter table sync.user_plugin_settings enable row level security;
alter table sync.user_plugin_data enable row level security;
alter table sync.clipboard_history enable row level security;
alter table sync.user_revisions enable row level security;

-- Keep scalar keys in the feed so looking up a single edit can use its table's primary key.
create view sync.feed (user_id, area, key, subkey, revision, deleted_at, body) with (security_invoker = true) as
  select id, 'profile'::text, 'name'::text, ''::text, revision, deleted_at, to_jsonb(display_name) from sync.users
  union all select user_id, 'preferences', key, '', revision, deleted_at, value from sync.user_settings
  union all select i.user_id, 'installations', i.plugin_id::text, '', i.revision, i.deleted_at,
    jsonb_build_object('version', i.version, 'enabled', i.enabled, 'sha256', p.sha256)
    from sync.user_plugins i left join sync.plugin_packages p on p.id = i.package_id
  union all select user_id, 'options', plugin_id::text, '', revision, deleted_at,
    jsonb_build_object('schema', schema_hash, 'values', config) from sync.user_plugin_settings
  union all select user_id, 'entries', plugin_id::text, key, revision, deleted_at,
    jsonb_build_object('value', value) from sync.user_plugin_data
  union all select user_id, 'clipboard', id::text, '', revision, deleted_at,
    jsonb_build_object('copiedAt', (extract(epoch from copied_at) * 1000)::bigint, 'pinned', pinned, 'text', text, 'image',
      case when image_hash is not null then jsonb_build_object('digest', image_hash, 'mime', image_mime,
        'bytes', image_size_bytes, 'width', image_width, 'height', image_height) end) from sync.clipboard_history;

create function sync.page(p_area text, p_after bigint) returns jsonb
language plpgsql stable security definer set search_path = '' as $$
declare actor uuid := auth.uid();
begin
  if actor is null then raise sqlstate '42501' using message = 'Sign in required'; end if;
  if p_area is null or p_area not in ('profile','preferences','installations','options','entries','clipboard')
     or p_after is null or p_after < 0 then
    raise sqlstate '22023' using message = 'Invalid workspace cursor';
  end if;
  return (select coalesce(jsonb_agg(jsonb_build_object(
      'key', case when p_area = 'entries' then array[key, subkey] else array[key] end,
      'revision', revision, 'body', case when deleted_at is null then body end) order by revision), '[]'::jsonb)
    from (select key, subkey, revision, deleted_at, body from sync.feed
      where user_id = actor and area = p_area and revision > p_after order by revision limit 24) page);
end;
$$;

create function sync.commit_changes(p_area text, p_edits jsonb) returns jsonb
language plpgsql security definer set search_path = '' as $$
declare
  actor uuid := auth.uid();
  head bigint;
  edit jsonb;
  entry text[];
  expected bigint;
  previous bigint;
  previous_body jsonb;
  body jsonb;
  image jsonb;
  copied_ms bigint;
  removed timestamptz;
  receipts jsonb := '[]';
begin
  if actor is null then raise sqlstate '42501' using message = 'Sign in required'; end if;
  if p_area is null or p_area not in ('profile','preferences','installations','options','entries','clipboard')
     or jsonb_typeof(p_edits) is distinct from 'array' then
    raise sqlstate '22023' using message = 'Invalid workspace batch';
  end if;
  if jsonb_array_length(p_edits) not between 1 and 24 or octet_length(p_edits::text) > 2400000 then
    raise sqlstate '22023' using message = 'Workspace batch exceeds limits';
  end if;

  insert into sync.user_revisions (user_id) values (actor) on conflict do nothing;
  -- Serialize writers per account: a pull must never skip an earlier uncommitted revision.
  select last_revision into strict head from sync.user_revisions where user_id = actor for update;
  for edit in select value from jsonb_array_elements(p_edits) loop
    if jsonb_typeof(edit->'key') is distinct from 'array' or jsonb_typeof(edit->'expected') is distinct from 'number'
       or not (edit ? 'body') then raise sqlstate '22023' using message = 'Invalid workspace edit'; end if;
    select array_agg(part #>> '{}' order by position) into entry
      from jsonb_array_elements(edit->'key') with ordinality as keys(part, position) where jsonb_typeof(part) = 'string';
    expected := (edit->>'expected')::bigint;
    if expected < 0 or cardinality(entry) is distinct from (case when p_area = 'entries' then 2 else 1 end)
       or cardinality(entry) <> jsonb_array_length(edit->'key') or octet_length(entry[1]) > 128
       or octet_length(entry[2]) > 128 or (p_area = 'profile' and entry[1] <> 'name') then
      raise sqlstate '22023' using message = 'Invalid workspace key';
    end if;
    body := nullif(edit->'body', 'null'::jsonb);
    removed := case when body is null then statement_timestamp() end;
    select f.revision, case when f.deleted_at is null then f.body end into previous, previous_body
      from sync.feed f where f.user_id = actor and f.area = p_area and f.key = entry[1] and f.subkey = coalesce(entry[2], '');
    previous := coalesce(previous, 0);
    if body is not distinct from previous_body then
      receipts := receipts || to_jsonb(previous);
      continue;
    end if;
    if expected <> previous then
      receipts := receipts || 'null'::jsonb;
      continue;
    end if;
    head := head + 1;
    case p_area
      when 'profile' then
        if body is not null and jsonb_typeof(body) <> 'string' then raise sqlstate '22023' using message = 'Invalid display name'; end if;
        insert into sync.users (id, display_name, revision, deleted_at) values (actor, body #>> '{}', head, removed)
          on conflict (id) do update set display_name = excluded.display_name, revision = excluded.revision, deleted_at = excluded.deleted_at;
      when 'preferences' then
        insert into sync.user_settings (user_id, key, value, revision, deleted_at) values (actor, entry[1], body, head, removed)
          on conflict (user_id, key) do update set value = excluded.value, revision = excluded.revision, deleted_at = excluded.deleted_at;
      when 'installations' then
        if body is null then
          update sync.user_plugins set version = null, enabled = null, package_id = null, revision = head, deleted_at = removed
            where user_id = actor and plugin_id = entry[1];
        else
          -- The only client-side mutation of a live install is toggling the exact package it owns.
          if jsonb_typeof(body->'enabled') is distinct from 'boolean' then raise sqlstate '22023' using message = 'Invalid plugin state'; end if;
          if previous_body is null or (body - 'enabled') is distinct from (previous_body - 'enabled') then
            raise sqlstate '42501' using message = 'Verified upload required';
          end if;
          update sync.user_plugins set enabled = (body->>'enabled')::boolean, revision = head
            where user_id = actor and plugin_id = entry[1];
        end if;
      when 'options' then
        if body is not null and (jsonb_typeof(body->'schema') is distinct from 'string' or (body - array['schema','values']) <> '{}') then
          raise sqlstate '22023' using message = 'Invalid plugin settings';
        end if;
        insert into sync.user_plugin_settings (user_id, plugin_id, schema_hash, config, revision, deleted_at)
          values (actor, entry[1], body->>'schema', body->'values', head, removed)
          on conflict (user_id, plugin_id) do update set schema_hash = excluded.schema_hash, config = excluded.config,
            revision = excluded.revision, deleted_at = excluded.deleted_at;
      when 'entries' then
        if body is not null and (body - 'value') <> '{}'::jsonb then raise sqlstate '22023' using message = 'Invalid plugin data'; end if;
        insert into sync.user_plugin_data (user_id, plugin_id, key, value, revision, deleted_at)
          values (actor, entry[1], entry[2], body->'value', head, removed)
          on conflict (user_id, plugin_id, key) do update set value = excluded.value, revision = excluded.revision, deleted_at = excluded.deleted_at;
      when 'clipboard' then
        if body is not null and previous > 0 and (previous_body is null or (body - 'pinned') <> (previous_body - 'pinned')) then
          raise sqlstate '22023' using message = 'Clipboard content is immutable';
        end if;
        if body is not null and (jsonb_typeof(body->'copiedAt') is distinct from 'number'
            or jsonb_typeof(body->'pinned') is distinct from 'boolean' or coalesce(jsonb_typeof(body->'text'), '') not in ('null','string')
            or coalesce(jsonb_typeof(body->'image'), '') not in ('null','object') or (body - array['copiedAt','pinned','text','image']) <> '{}') then
          raise sqlstate '22023' using message = 'Invalid clipboard history';
        end if;
        image := nullif(body->'image', 'null'::jsonb);
        if image is not null and (jsonb_typeof(image->'digest') is distinct from 'string' or jsonb_typeof(image->'mime') is distinct from 'string'
            or jsonb_typeof(image->'bytes') is distinct from 'number' or jsonb_typeof(image->'width') is distinct from 'number'
            or jsonb_typeof(image->'height') is distinct from 'number' or (image - array['digest','mime','bytes','width','height']) <> '{}') then
          raise sqlstate '22023' using message = 'Invalid clipboard image';
        end if;
        copied_ms := (body->>'copiedAt')::bigint;
        if image is not null and not exists (select 1 from storage.objects where bucket_id = 'workspace-clipboard'
            and name = actor::text || '/' || entry[1] || '/' || (image->>'digest')
            and metadata->>'size' = image->>'bytes' and metadata->>'mimetype' = image->>'mime') then
          raise sqlstate '22023' using message = 'Clipboard image has not been uploaded';
        end if;
        insert into sync.clipboard_history (user_id, id, copied_at, pinned, text, image_hash, image_mime,
            image_size_bytes, image_width, image_height, revision, deleted_at)
          values (actor, entry[1], to_timestamp(copied_ms / 1000) + (copied_ms % 1000) * interval '1 millisecond',
            (body->>'pinned')::boolean, body->>'text', image->>'digest', image->>'mime', (image->>'bytes')::integer,
            (image->>'width')::integer, (image->>'height')::integer, head, removed)
          on conflict (user_id, id) do update set copied_at = excluded.copied_at, pinned = excluded.pinned,
            text = excluded.text, image_hash = excluded.image_hash, image_mime = excluded.image_mime,
            image_size_bytes = excluded.image_size_bytes, image_width = excluded.image_width, image_height = excluded.image_height,
            revision = excluded.revision, deleted_at = excluded.deleted_at;
    end case;
    receipts := receipts || to_jsonb(head);
  end loop;
  update sync.user_revisions set last_revision = head where user_id = actor and last_revision <> head;
  return receipts;
end;
$$;

-- Only the Edge verifier calls this, after authenticating the uploader and checking the actual ZIP.
create function sync.publish_package(p_user uuid, p_plugin text, p_version text, p_hash text, p_size integer,
  p_enabled boolean, p_expected bigint) returns bigint language plpgsql security definer set search_path = '' as $$
declare head bigint; previous sync.user_plugins; package uuid;
begin
  if p_expected is null or p_expected < 0 or p_enabled is null or p_user is null then
    raise sqlstate '22023' using message = 'Invalid package publication';
  end if;
  if not exists (select 1 from storage.objects where bucket_id = 'plugin-packages' and name = p_hash || '.zip'
      and metadata->>'size' = p_size::text and metadata->>'mimetype' = 'application/zip') then
    raise sqlstate '22023' using message = 'Missing verified archive';
  end if;
  insert into sync.user_revisions (user_id) values (p_user) on conflict do nothing;
  select last_revision into strict head from sync.user_revisions where user_id = p_user for update;
  select * into previous from sync.user_plugins where user_id = p_user and plugin_id = p_plugin;
  if previous.enabled = p_enabled and exists (select 1 from sync.plugin_packages where id = previous.package_id
      and sha256 = p_hash and plugin_id = p_plugin and version = p_version and size_bytes = p_size) then
    return previous.revision;
  end if;
  if coalesce(previous.revision, 0) <> p_expected then return null; end if;
  insert into sync.plugin_packages (plugin_id, version, sha256, size_bytes) values (p_plugin, p_version, p_hash, p_size)
    on conflict (sha256) do nothing;
  select id into strict package from sync.plugin_packages
    where sha256 = p_hash and plugin_id = p_plugin and version = p_version and size_bytes = p_size;
  head := head + 1;
  insert into sync.user_plugins (user_id, plugin_id, version, package_id, enabled, revision)
    values (p_user, p_plugin, p_version, package, p_enabled, head) on conflict (user_id, plugin_id) do update set
    version = excluded.version, package_id = excluded.package_id, enabled = excluded.enabled, revision = excluded.revision, deleted_at = null;
  update sync.user_revisions set last_revision = head where user_id = p_user;
  return head;
end;
$$;

insert into storage.buckets (id, name, public, file_size_limit, allowed_mime_types) values
  ('workspace-clipboard', 'workspace-clipboard', false, 10485760, array['image/png','image/jpeg','image/gif','image/webp','image/bmp','image/tiff','image/x-icon']),
  ('plugin-uploads', 'plugin-uploads', false, 134217728, array['application/zip']),
  ('plugin-packages', 'plugin-packages', false, 134217728, array['application/zip']);

create function sync.owns_package(object_name text) returns boolean language sql stable security definer set search_path = '' as $$
  select exists (select 1 from sync.user_plugins i join sync.plugin_packages p on p.id = i.package_id
    where i.user_id = (select auth.uid()) and i.deleted_at is null and p.sha256 = left(object_name, 64)
      and object_name = p.sha256 || '.zip');
$$;
create function sync.image_retired(p_name text) returns boolean language sql stable security definer set search_path = '' as $$
  select exists (select 1 from sync.clipboard_history where user_id = (select auth.uid())
    and id = split_part(p_name, '/', 2) and deleted_at is not null);
$$;
create function sync.retired_images() returns jsonb language sql stable security definer set search_path = '' as $$
  select coalesce(jsonb_agg(name order by name), '[]'::jsonb) from (
    select name from storage.objects where bucket_id = 'workspace-clipboard'
      and name collate "C" like (select auth.uid())::text || '/%' and sync.image_retired(name) order by name limit 24
  ) images;
$$;

create policy clipboard_upload on storage.objects for insert to authenticated with check (
  bucket_id = 'workspace-clipboard' and name ~ ('^' || (select auth.uid())::text
    || '/clipboard-[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/[0-9a-f]{64}$')
  and not sync.image_retired(name));
create policy clipboard_read on storage.objects for select to authenticated using (
  bucket_id = 'workspace-clipboard' and split_part(name, '/', 1) = (select auth.uid())::text);
create policy clipboard_cleanup on storage.objects for delete to authenticated using (
  bucket_id = 'workspace-clipboard' and split_part(name, '/', 1) = (select auth.uid())::text and sync.image_retired(name));
create policy plugin_upload on storage.objects for insert to authenticated with check (
  bucket_id = 'plugin-uploads' and (select storage.allow_only_operation('object.upload'))
  and name ~ ('^' || (select auth.uid())::text || '/[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}\.zip$'));
create policy package_download on storage.objects for select to authenticated using (
  bucket_id = 'plugin-packages' and (select storage.allow_only_operation('object.get_authenticated')) and sync.owns_package(name));

-- Expose invoker wrappers, not tables or privileged functions, through the public Data API.
create function public.workspace_page(p_area text, p_after bigint) returns jsonb
language sql stable set search_path = '' as $$ select sync.page(p_area, p_after); $$;
create function public.workspace_commit(p_area text, p_edits jsonb) returns jsonb
language sql set search_path = '' as $$ select sync.commit_changes(p_area, p_edits); $$;
create function public.workspace_retired_images() returns jsonb
language sql stable set search_path = '' as $$ select sync.retired_images(); $$;
create function public.workspace_publish_package(p_user uuid, p_plugin text, p_version text, p_hash text, p_size integer,
  p_enabled boolean, p_expected bigint) returns jsonb language sql set search_path = '' as $$
  select jsonb_build_object('revision', sync.publish_package(p_user, p_plugin, p_version, p_hash, p_size, p_enabled, p_expected));
$$;

revoke all on all tables in schema sync from public, anon, authenticated, service_role;
revoke all on all functions in schema sync from public, anon, authenticated, service_role;
revoke all on function public.workspace_page(text,bigint), public.workspace_commit(text,jsonb), public.workspace_retired_images(),
  public.workspace_publish_package(uuid,text,text,text,integer,boolean,bigint) from public, anon, authenticated, service_role;
grant usage on schema sync to authenticated, service_role;
grant execute on function sync.page(text,bigint), sync.commit_changes(text,jsonb), sync.retired_images(), sync.image_retired(text),
  sync.owns_package(text), public.workspace_page(text,bigint), public.workspace_commit(text,jsonb), public.workspace_retired_images() to authenticated;
grant execute on function sync.publish_package(uuid,text,text,text,integer,boolean,bigint),
  public.workspace_publish_package(uuid,text,text,text,integer,boolean,bigint) to service_role;
notify pgrst, 'reload schema';
