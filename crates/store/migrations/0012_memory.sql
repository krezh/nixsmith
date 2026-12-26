ALTER TABLE steps ADD COLUMN memory bigint CHECK (memory > 0);
COMMENT ON COLUMN steps.memory IS 'Bytes that its next pod gets, or its running pod has, if that is not the usual limit';
