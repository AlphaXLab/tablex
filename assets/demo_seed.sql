INSERT INTO customers (id, name, email, city, is_active, verified) VALUES
    (1, 'Ada Lovelace', 'ada@example.com', 'London', 1, 1),
    (2, 'Grace Hopper', 'grace@example.com', 'New York', 0, 0),
    (3, 'Margaret Hamilton', 'margaret@example.com', 'Cambridge', NULL, NULL),
    (4, 'Katherine Johnson', 'katherine@example.com', 'Hampton', 1, 0);

INSERT INTO orders (id, customer_id, total, status) VALUES
    (1, 1, 120.50, 'paid'),
    (2, 1, 80.00, 'paid'),
    (3, 2, 42.25, 'pending'),
    (4, 3, 250.00, 'paid'),
    (5, 3, 15.75, 'refunded');
