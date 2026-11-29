create table sync.user_devices (
  user_id uuid not null references auth.users(id) on delete cascade,
  id uuid not null,
  name text not null check (char_length(btrim(name)) between 1 and 80 and name !~ '[[:cntrl:]]'),
  platform text not null check (char_length(platform) between 1 and 32 and platform !~ '[[:cntrl:]]'),
  version text not null check (char_length(version) between 1 and 64 and version !~ '[[:cntrl:]]'),
  last_seen_at timestamptz not null default now(),
  primary key (user_id, id)
);
alter table sync.user_devices enable row level security;
revoke all on sync.user_devices from public, anon, authenticated, service_role;

create function sync.overview(p_id uuid, p_name text, p_platform text, p_version text, p_details boolean) returns jsonb
language plpgsql security definer set search_path = '' as $$
declare actor uuid := auth.uid();
begin
  if actor is null then raise sqlstate '42501' using message = 'Sign in required'; end if;
  insert into sync.user_devices as d (user_id, id, name, platform, version)
    values (actor, p_id, p_name, p_platform, p_version)
    on conflict (user_id, id) do update set name=excluded.name, platform=excluded.platform,
      version=excluded.version, last_seen_at=excluded.last_seen_at
    where d.last_seen_at < now() - interval '1 minute'
      or (d.name,d.platform,d.version) is distinct from (excluded.name,excluded.platform,excluded.version);
  -- Background sync only records activity; it must not scan an account's payloads.
  if not p_details then return null; end if;
  return jsonb_build_object(
    'devices', (select jsonb_agg(jsonb_build_object('id',id,'name',name,'platform',platform,'version',version,
        'current',id=p_id,'lastSeenAt',(extract(epoch from last_seen_at)*1000)::bigint)
        order by (id=p_id) desc, last_seen_at desc, id)
      from (select * from sync.user_devices where user_id=actor
        order by (id=p_id) desc, last_seen_at desc, id limit 50) recent),
    'usage', (select jsonb_build_object(
      'payloadBytes', (select coalesce(sum(octet_length(body::text)),0) from sync.feed
        where user_id=actor and deleted_at is null and area<>'profile'),
      'clipboardItems', count(*), 'imageBytes', coalesce(sum(image_size_bytes),0),
      'packageBytes', (select coalesce(sum(p.size_bytes),0) from sync.user_plugins i
        join sync.plugin_packages p on i.package_id=p.id where i.user_id=actor and i.deleted_at is null),
      'imageLimit', (select least(file_size_limit,10485760) from storage.buckets where id='workspace-clipboard'),
      'packageLimit', (select case when count(*)=2 then least(min(file_size_limit),134217728) end
        from storage.buckets where id in ('plugin-uploads','plugin-packages')))
      from sync.clipboard_history where user_id=actor and deleted_at is null));
end;
$$;

create function public.workspace_overview(p_id uuid, p_name text, p_platform text, p_version text, p_details boolean) returns jsonb
language sql security invoker set search_path = '' as $$
  select sync.overview(p_id,p_name,p_platform,p_version,p_details);
$$;
revoke all on function sync.overview(uuid,text,text,text,boolean), public.workspace_overview(uuid,text,text,text,boolean)
  from public, anon, authenticated, service_role;
grant execute on function sync.overview(uuid,text,text,text,boolean), public.workspace_overview(uuid,text,text,text,boolean) to authenticated;
notify pgrst, 'reload schema';
