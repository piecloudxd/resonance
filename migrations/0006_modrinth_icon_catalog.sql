UPDATE modpacks
SET icon_symbol = CASE icon_symbol
    WHEN '⬡' THEN 'mr-pack'
    WHEN '✦' THEN 'orb'
    WHEN '⚒' THEN 'wrench'
    WHEN '🌿' THEN 'grass-block'
    WHEN '🔥' THEN 'campfire'
    WHEN '💎' THEN 'orb'
    WHEN '🌙' THEN 'beacon'
    WHEN '⚙' THEN 'cogwheel'
    WHEN '🧭' THEN 'globe'
    WHEN '🐉' THEN 'ender-dragon'
    WHEN '🌸' THEN 'moobloom'
    WHEN '🪄' THEN 'gizmo'
    WHEN '⛏' THEN 'pickaxe'
    WHEN '🧪' THEN 'cooking-pot'
    WHEN '🌊' THEN 'globe'
    WHEN '☀' THEN 'beacon'
    ELSE icon_symbol
END;

UPDATE modpacks
SET icon_background = CASE icon_background
    WHEN '#7c3aed' THEN 'purple'
    WHEN '#2563eb' THEN 'blue'
    WHEN '#0891b2' THEN 'blue'
    WHEN '#059669' THEN 'green'
    WHEN '#65a30d' THEN 'lime'
    WHEN '#ca8a04' THEN 'yellow'
    WHEN '#ea580c' THEN 'orange'
    WHEN '#dc2626' THEN 'rose'
    WHEN '#db2777' THEN 'pink'
    WHEN '#64748b' THEN 'gray'
    WHEN '#1f2937' THEN 'dark_gray'
    WHEN '#f8fafc' THEN 'light_gray'
    ELSE icon_background
END;

ALTER TABLE modpacks ALTER COLUMN icon_symbol SET DEFAULT 'mr-pack';
ALTER TABLE modpacks ALTER COLUMN icon_background SET DEFAULT 'purple';
