-- Only live clipboard attachments consume this account quota, not plugin ZIPs or text.
create function sync.clipboard_quota() returns bigint language sql immutable set search_path = '' as $$ select 1073741824::bigint $$;

alter table sync.clipboard_history add column files jsonb,
  add column evicted boolean not null default false check (not evicted or deleted_at is not null),
  add column file_bytes bigint not null default 0 check (file_bytes >= 0),
  drop constraint clipboard_history_check2,
  add constraint clipboard_history_content check (case when deleted_at is null then
    copied_at is not null and pinned is not null and num_nonnulls(text, image_hash, files) > 0
    else num_nonnulls(copied_at, pinned, text, image_hash, files) = 0 and file_bytes = 0 end);
create index clipboard_attachment_age on sync.clipboard_history (user_id, copied_at, id)
  where deleted_at is null and not pinned and (file_bytes > 0 or image_size_bytes > 0);

-- A short-lived manifest admits exactly these object names; interrupted transfers never evict history.
create table sync.clipboard_uploads (
  user_id uuid references auth.users(id) on delete cascade, id sync.clipboard_id,
  objects jsonb not null, bytes bigint not null, expires_at timestamptz not null,
  primary key(user_id,id)
);
alter table sync.clipboard_uploads enable row level security;
revoke all on sync.clipboard_uploads from public, anon, authenticated, service_role;

create function sync.clip_manifest(image jsonb, files jsonb) returns jsonb
language plpgsql immutable set search_path = '' as $$
declare objects jsonb := '{}'; f jsonb; i integer := 0; filename text;
begin
  if image is not null then
    if jsonb_typeof(image->'digest') is distinct from 'string' or image->>'digest' !~ '^[0-9a-f]{64}$'
      or jsonb_typeof(image->'bytes') is distinct from 'number' or image->>'bytes' !~ '^[0-9]{1,8}$'
      or (image->>'bytes')::integer not between 1 and 10485760 or jsonb_typeof(image->'mime') is distinct from 'string'
      or image->>'mime' not in ('image/png','image/jpeg','image/gif','image/webp','image/bmp','image/tiff','image/x-icon') then
      raise sqlstate '22023' using message='Invalid clipboard image'; end if;
    objects := jsonb_build_object(image->>'digest',jsonb_build_object('size',image->'bytes','mimetype',image->'mime'));
  end if;
  if files is not null then
    if jsonb_typeof(files) <> 'array' or jsonb_array_length(files) not between 1 and 256 then
      raise sqlstate '22023' using message='Invalid clipboard files'; end if;
    for f in select value from jsonb_array_elements(files) loop
      filename := f->>'name';
      if jsonb_typeof(f) <> 'object' or (f - array['name','digest','bytes']) <> '{}'
        or jsonb_typeof(f->'name') is distinct from 'string' or octet_length(filename) not between 1 and 1024
        or filename ~ '[[:cntrl:]/\\:*?"<>|]' or filename ~ '[. ]$' or filename ~* '^(con|prn|aux|nul|com[0-9]|lpt[0-9])(\.|$)'
        or jsonb_typeof(f->'digest') is distinct from 'string' or f->>'digest' !~ '^[0-9a-f]{64}$'
        or jsonb_typeof(f->'bytes') is distinct from 'number' or f->>'bytes' !~ '^[0-9]{1,8}$'
        or (f->>'bytes')::integer > 10485760 then raise sqlstate '22023' using message='Invalid clipboard file'; end if;
      objects := objects || jsonb_build_object('file-' || i || '-' || (f->>'digest'),
        jsonb_build_object('size',f->'bytes','mimetype','application/octet-stream'));
      i := i + 1;
    end loop;
  end if;
  return objects;
end;
$$;

-- NULL means even all eligible history together cannot make room. Never sacrifice newer history to backfill an old unpinned clip.
create function sync.clip_space(actor uuid, clip text, copied timestamptz, favorite boolean, incoming bigint) returns bigint
language sql stable set search_path = '' as $$
  select case when needed <= reclaimable then greatest(0,needed) end from (
    select coalesce(sum(size),0) + incoming - sync.clipboard_quota() needed,
      coalesce(sum(size) filter (where not pinned and (favorite or (copied_at,id) < (copied,clip))),0) reclaimable
    from (select id,copied_at,pinned,file_bytes + coalesce(image_size_bytes,0) size from sync.clipboard_history
      where user_id=actor and deleted_at is null and (image_size_bytes > 0 or file_bytes > 0)) h
  ) space;
$$;

create function sync.prepare_clip(p_id sync.clipboard_id, p_body jsonb) returns text
language plpgsql security definer set search_path = '' as $$
declare actor uuid := auth.uid(); manifest jsonb; total bigint; largest integer; single_limit bigint;
begin
  if actor is null then raise sqlstate '42501' using message='Sign in required'; end if;
  if p_id is null or octet_length(p_body::text) > 650000 or jsonb_typeof(p_body->'pinned') is distinct from 'boolean'
    or jsonb_typeof(p_body->'copiedAt') is distinct from 'number' then raise sqlstate '22023' using message='Invalid clipboard upload'; end if;
  manifest := sync.clip_manifest(nullif(p_body->'image','null'),p_body->'files');
  select sum((value->>'size')::bigint), max((value->>'size')::integer) into total,largest from jsonb_each(manifest);
  if total is null then raise sqlstate '22023' using message='Missing clipboard attachments'; end if;
  select least(file_size_limit,10485760) into strict single_limit from storage.buckets where id='workspace-clipboard';
  if largest > single_limit then return 'too_large'; end if;
  insert into sync.user_revisions(user_id) values(actor) on conflict do nothing;
  perform 1 from sync.user_revisions where user_id=actor for update;
  if exists(select from sync.clipboard_history where user_id=actor and id=p_id) then return 'stale'; end if;
  if sync.clip_space(actor,p_id,to_timestamp((p_body->>'copiedAt')::double precision / 1000), (p_body->>'pinned')::boolean,total) is null then return 'quota'; end if;
  delete from sync.clipboard_uploads where user_id=actor and expires_at <= now();
  if exists(select from sync.clipboard_uploads where user_id=actor and id=p_id and objects <> manifest) then return 'busy'; end if;
  if (select coalesce(sum(bytes),0)+total > sync.clipboard_quota() or count(*) >= 32 from sync.clipboard_uploads where user_id=actor and id<>p_id) then return 'busy'; end if;
  insert into sync.clipboard_uploads values(actor,p_id,manifest,total,now()+interval '1 hour')
    on conflict(user_id,id) do update set expires_at=excluded.expires_at;
  return 'ready';
end;
$$;
create function public.workspace_prepare_clip(p_id text, p_body jsonb) returns text language sql security invoker set search_path = '' as $$
  select sync.prepare_clip(p_id::sync.clipboard_id,p_body);
$$;

create function sync.clip_upload_allowed(p_name text, p_metadata jsonb) returns boolean language sql stable security definer set search_path = '' as $$
  select exists(select from sync.clipboard_uploads u where u.user_id=(select auth.uid()) and u.expires_at > now()
    and u.id=split_part(p_name,'/',2) and p_name=u.user_id::text || '/' || u.id || '/' || split_part(p_name,'/',3)
    and u.objects ? split_part(p_name,'/',3) and (p_metadata->>'size' is null or
      p_metadata @> (u.objects->split_part(p_name,'/',3))));
$$;
alter policy clipboard_upload on storage.objects with check (bucket_id='workspace-clipboard' and sync.clip_upload_allowed(name,metadata));
update storage.buckets set allowed_mime_types=array_append(allowed_mime_types,'application/octet-stream')
  where id='workspace-clipboard' and not ('application/octet-stream'=any(allowed_mime_types));


create or replace view sync.feed (user_id, area, key, subkey, revision, deleted_at, body) with (security_invoker = true) as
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
    case when evicted then '{"evicted":true}'::jsonb else
    jsonb_build_object('copiedAt', (extract(epoch from copied_at) * 1000)::bigint, 'pinned', pinned, 'text', text, 'image',
      case when image_hash is not null then jsonb_build_object('digest', image_hash, 'mime', image_mime,
        'bytes', image_size_bytes, 'width', image_width, 'height', image_height) end) || case when files is null then '{}'::jsonb else jsonb_build_object('files',files) end end from sync.clipboard_history;

create or replace function sync.page(p_area text, p_after bigint) returns jsonb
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
      'revision', revision, 'body', case when deleted_at is null or (p_area='clipboard' and body='{"evicted":true}'::jsonb) then body end) order by revision), '[]'::jsonb)
    from (select key, subkey, revision, deleted_at, body from sync.feed
      where user_id = actor and area = p_area and revision > p_after order by revision limit 24) page);
end;
$$;

create or replace function sync.commit_changes(p_area text, p_edits jsonb) returns jsonb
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
  files jsonb; manifest jsonb; incoming bigint; shortage bigint; victim record;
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
            or coalesce(jsonb_typeof(body->'image'), '') not in ('null','object') or (body - array['copiedAt','pinned','text','image','files']) <> '{}') then
          raise sqlstate '22023' using message = 'Invalid clipboard history';
        end if;
        image := nullif(body->'image', 'null'::jsonb);
        if image is not null and (jsonb_typeof(image->'digest') is distinct from 'string' or jsonb_typeof(image->'mime') is distinct from 'string'
            or jsonb_typeof(image->'bytes') is distinct from 'number' or jsonb_typeof(image->'width') is distinct from 'number'
            or jsonb_typeof(image->'height') is distinct from 'number' or (image - array['digest','mime','bytes','width','height']) <> '{}') then
          raise sqlstate '22023' using message = 'Invalid clipboard image';
        end if;
        copied_ms := (body->>'copiedAt')::bigint;
        files := body->'files';
        manifest := sync.clip_manifest(image,files);
        select coalesce(sum((value->>'size')::bigint),0) into incoming from jsonb_each(manifest);
        if previous = 0 and manifest <> '{}' then
          if exists(select from jsonb_each(manifest) b where not exists(select from storage.objects o
            where o.bucket_id='workspace-clipboard' and o.name=actor::text || '/' || entry[1] || '/' || b.key
              and o.metadata @> b.value)) then raise sqlstate '22023' using message='Clipboard attachment has not been uploaded'; end if;
          if not exists(select from sync.clipboard_uploads u where u.user_id=actor and u.id=entry[1]
              and u.objects=manifest and u.expires_at > now()) then
            receipts := receipts || 'null'::jsonb; head := head - 1; continue;
          end if;
          shortage := sync.clip_space(actor,entry[1],to_timestamp(copied_ms::double precision/1000),(body->>'pinned')::boolean,incoming);
          if shortage is null then
            update sync.clipboard_uploads set expires_at=now() where user_id=actor and id=entry[1];
            receipts := receipts || '-1'::jsonb; head := head - 1; continue;
          end if;
          delete from sync.clipboard_uploads where user_id=actor and id=entry[1];
          if shortage > 0 then
            for victim in select id, file_bytes + coalesce(image_size_bytes,0) size from sync.clipboard_history
              where user_id=actor and deleted_at is null and not pinned and (file_bytes > 0 or image_size_bytes > 0)
                and ((body->>'pinned')::boolean or (copied_at,id) < (to_timestamp(copied_ms::double precision/1000),entry[1]))
              order by copied_at,id loop
              update sync.clipboard_history set copied_at=null,pinned=null,text=null,image_hash=null,image_mime=null,
                image_size_bytes=null,image_width=null,image_height=null,files=null,file_bytes=0,evicted=true,revision=head,deleted_at=statement_timestamp()
                where user_id=actor and id=victim.id;
              head := head + 1; shortage := shortage - victim.size; exit when shortage <= 0;
            end loop;
          end if;
        end if;
        insert into sync.clipboard_history (user_id, id, copied_at, pinned, text, image_hash, image_mime,
            image_size_bytes, image_width, image_height, files, file_bytes, revision, deleted_at)
          values (actor, entry[1], to_timestamp(copied_ms / 1000) + (copied_ms % 1000) * interval '1 millisecond',
            (body->>'pinned')::boolean, body->>'text', image->>'digest', image->>'mime', (image->>'bytes')::integer,
            (image->>'width')::integer, (image->>'height')::integer, files, incoming - coalesce((image->>'bytes')::integer,0), head, removed)
          on conflict (user_id, id) do update set copied_at = excluded.copied_at, pinned = excluded.pinned,
            text = excluded.text, image_hash = excluded.image_hash, image_mime = excluded.image_mime,
            image_size_bytes = excluded.image_size_bytes, image_width = excluded.image_width, image_height = excluded.image_height, files=excluded.files, file_bytes=excluded.file_bytes,
            revision = excluded.revision, deleted_at = excluded.deleted_at;
    end case;
    receipts := receipts || to_jsonb(head);
  end loop;
  update sync.user_revisions set last_revision = head where user_id = actor and last_revision <> head;
  return receipts;
end;
$$;

drop function public.workspace_overview(uuid,text,text,text,boolean);
drop function sync.overview(uuid,text,text,text,boolean);
create function sync.overview(p_id uuid, p_name text, p_platform text, p_version text, p_section text) returns jsonb
language plpgsql security definer set search_path = '' as $$
declare actor uuid := auth.uid(); result jsonb := '{}';
begin
  if actor is null then raise sqlstate '42501' using message = 'Sign in required'; end if;
  if p_section is null or p_section not in ('all','presence','devices','usage') then raise sqlstate '22023' using message='Invalid overview section'; end if;
  if p_section <> 'usage' then
    insert into sync.user_devices as d (user_id, id, name, platform, version)
      values (actor, p_id, p_name, p_platform, p_version)
      on conflict (user_id, id) do update set name=excluded.name, platform=excluded.platform,
        version=excluded.version, last_seen_at=excluded.last_seen_at
      where d.last_seen_at < now() - interval '1 minute'
        or (d.name,d.platform,d.version) is distinct from (excluded.name,excluded.platform,excluded.version);
    if p_section='presence' then return null; end if;
    result := jsonb_build_object(
      'devices', (select jsonb_agg(jsonb_build_object('id',id,'name',name,'platform',platform,'version',version,
          'current',id=p_id,'lastSeenAt',(extract(epoch from last_seen_at)*1000)::bigint)
          order by (id=p_id) desc, last_seen_at desc, id)
        from (select * from sync.user_devices where user_id=actor
          order by (id=p_id) desc, last_seen_at desc, id limit 50) recent));
    if p_section='devices' then return result; end if;
  end if;
  return result || jsonb_build_object(
    'usage', (select jsonb_build_object(
      'payloadBytes', (select coalesce(sum(octet_length(body::text)),0) from sync.feed
        where user_id=actor and deleted_at is null and area<>'profile'),
      'clipboardItems', count(*), 'imageBytes', coalesce(sum(image_size_bytes),0),
      'fileBytes', coalesce(sum(file_bytes),0), 'attachmentQuota', sync.clipboard_quota(),
      'packageBytes', (select coalesce(sum(p.size_bytes),0) from sync.user_plugins i
        join sync.plugin_packages p on i.package_id=p.id where i.user_id=actor and i.deleted_at is null),
      'imageLimit', (select least(file_size_limit,10485760) from storage.buckets where id='workspace-clipboard'),
      'packageLimit', (select case when count(*)=2 then least(min(file_size_limit),134217728) end
        from storage.buckets where id in ('plugin-uploads','plugin-packages')))
      from sync.clipboard_history where user_id=actor and deleted_at is null));
end;
$$;
create function public.workspace_overview(p_id uuid, p_name text, p_platform text, p_version text, p_details boolean, p_section text default 'all') returns jsonb
language sql security invoker set search_path = '' as $$
  select sync.overview(p_id,p_name,p_platform,p_version,case when p_details then p_section else 'presence' end);
$$;
revoke all on function sync.overview(uuid,text,text,text,text), public.workspace_overview(uuid,text,text,text,boolean,text) from public, anon, authenticated, service_role;
grant execute on function sync.overview(uuid,text,text,text,text), public.workspace_overview(uuid,text,text,text,boolean,text) to authenticated;

-- Storage deletes the actual bytes. Never delete storage.objects with SQL.
create function sync.clip_disposable(p_name text, born timestamptz) returns boolean language sql stable security definer set search_path = '' as $$
  select split_part(p_name,'/',1)=(select auth.uid())::text and (
    sync.image_retired(p_name) or ((born < now()-interval '1 hour' or exists(select from sync.clipboard_uploads
        where user_id=(select auth.uid()) and id=split_part(p_name,'/',2) and expires_at<=now()))
      and not exists(select from sync.clipboard_history h where h.user_id=(select auth.uid()) and h.id=split_part(p_name,'/',2) and h.deleted_at is null
        and (h.image_hash=split_part(p_name,'/',3) or exists(select from jsonb_array_elements(h.files) with ordinality f(v,i)
          where 'file-' || (i-1) || '-' || (v->>'digest')=split_part(p_name,'/',3))))
      and not sync.clip_upload_allowed(p_name,null)));
$$;
-- Listing is advisory. Recheck under the writer lock in case another device resumed the upload.
create function sync.clip_can_delete(p_name text, born timestamptz) returns boolean language plpgsql volatile security definer set search_path = '' as $$
declare actor uuid := auth.uid();
begin
  if sync.clip_disposable(p_name,born) is not true then return false; end if;
  insert into sync.user_revisions(user_id) values(actor) on conflict do nothing;
  perform 1 from sync.user_revisions where user_id=actor for update;
  return sync.clip_disposable(p_name,born);
end;
$$;
alter policy clipboard_cleanup on storage.objects using (bucket_id='workspace-clipboard' and sync.clip_can_delete(name,created_at));
create or replace function sync.retired_images() returns jsonb language sql stable security definer set search_path = '' as $$
  select coalesce(jsonb_agg(name order by name), '[]'::jsonb) from (select name from storage.objects where bucket_id='workspace-clipboard'
    and name collate "C" like (select auth.uid())::text || '/%' and sync.clip_disposable(name,created_at) order by name limit 256) garbage;
$$;
revoke all on function sync.clipboard_quota(), sync.clip_manifest(jsonb,jsonb), sync.clip_space(uuid,text,timestamptz,boolean,bigint),
  sync.prepare_clip(sync.clipboard_id,jsonb), public.workspace_prepare_clip(text,jsonb), sync.clip_upload_allowed(text,jsonb),sync.clip_disposable(text,timestamptz),sync.clip_can_delete(text,timestamptz)
  from public, anon, authenticated, service_role;
grant execute on function sync.prepare_clip(sync.clipboard_id,jsonb), public.workspace_prepare_clip(text,jsonb), sync.clip_upload_allowed(text,jsonb),sync.clip_can_delete(text,timestamptz) to authenticated;
notify pgrst, 'reload schema';
