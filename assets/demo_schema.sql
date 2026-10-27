-- Demo catalog created on first launch of "Open demo".
CREATE TABLE IF NOT EXISTS customers (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    email TEXT NOT NULL,
    city TEXT NOT NULL,
    is_active BOOLEAN DEFAULT 1,
    verified BOOLEAN DEFAULT 0
);

CREATE TABLE IF NOT EXISTS orders (
    id INTEGER PRIMARY KEY,
    customer_id INTEGER NOT NULL,
    total REAL NOT NULL,
    status TEXT NOT NULL,
    FOREIGN KEY (customer_id) REFERENCES customers (id)
);

CREATE VIEW IF NOT EXISTS customer_orders AS
SELECT
    c.id AS customer_id,
    c.name,
    c.city,
    COUNT(o.id) AS order_count,
    ROUND(COALESCE(SUM(o.total), 0), 2) AS total_spent
FROM customers AS c
LEFT JOIN orders AS o ON o.customer_id = c.id
GROUP BY c.id, c.name, c.city;
