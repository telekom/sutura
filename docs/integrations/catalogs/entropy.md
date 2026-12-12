---
title: Entropy Data
description: Read marketplace products and contracts as queryable catalog definitions.
---

# Entropy Data

Build with the optional `entropy` feature to read an Entropy Data marketplace.
Entropy Data Open Data Product Standard (ODPS v1) output ports may refer to an Open Data Contract Standard (ODCS v3) contract. The reader loads the product details and the referenced contract. A matching source binding supplies the warehouse for each schema.

```yaml
catalogs:
  - name: marketplace
    kind: entropy
    version: published-1
    endpoint: https://marketplace.example.com
    api_key_file: /run/secrets/marketplace-reader
    audience: open
    metric_property: sutura_metrics
    bindings:
      - match:
          type: postgres
          host: warehouse.example.com
          database: analytics
        source: warehouse
```

Declare the referenced source under `sources:`. A PostgreSQL binding must match the database configured on that source. BigQuery uses the server project and dataset. DuckDB uses an unqualified table on the attached file. The adapter refuses conflicting port and contract servers, ambiguous matches and unresolved ports. Model names must be distinct across the loaded products.

To use OAuth client credentials, replace `api_key_file` with an `oidc` block containing `token_endpoint`, `client_id` and `client_secret_file`. Set `scope` only if the issuer requires it. Both modes use the deployment identity to read metadata. The catalog audience controls visibility in sutura, and each warehouse controls access to its data.

## Certified metrics

Set the named ODCS custom property to an array of entries. Each entry supplies the metric name and the same certified definition format that sutura reads from DataHub. For example:

```json
[
  {
    "name": "revenue",
    "definition": {
      "model": "orders",
      "measure": {"simple": {"aggregate": "sum", "column": "amount"}},
      "time_column": "order_date",
      "grains": ["month"]
    }
  }
]
```

Set `physicalName` on a schema or column when the warehouse name differs from the contract name. A schema-level foreign key within one contract can become a many-to-one join when its target column is unique or is the whole primary key. Composite and property-level relationships refuse the load.

The adapter searches the loaded snapshot. The deadline covers the marketplace scan, and the response byte cap covers the combined product index, details and contract bodies. Runtime query identity and spending policy come from each source's configuration.

## Served test

The served fixture uses a loopback fake by default and a local DuckDB file. To run it against a disposable marketplace, set both `SUTURA_ENTROPY_TEST_ENDPOINT` and `SUTURA_ENTROPY_TEST_KEY_FILE`; the named product and contract must already exist and be visible to that key. Set neither to use the loopback fixture. The loopback run proves the sutura reader and query path; only the provisioned run checks a live marketplace deployment.
